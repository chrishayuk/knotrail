//! One directed MATCH with a single typed relationship. No general Cypher
//! expressions, implicit endpoints, writes, or unbounded paths.

use crate::{query::MOST_HOPS, Error, Filter, Output, Query};

struct Input<'a>(&'a str);

impl<'a> Input<'a> {
    fn eat(&mut self, token: &str) -> bool {
        if let Some(rest) = self.0.trim_start().strip_prefix(token) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn require(&mut self, token: &str) -> Result<(), Error> {
        self.eat(token).then_some(()).ok_or(Error::Syntax)
    }

    // Consume the entire word even for numbers, so e.g. 7RETURN cannot split.
    fn word(&mut self) -> Result<&'a str, Error> {
        let rest = self.0.trim_start();
        let n = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let (word, tail) = rest.split_at(n);
        self.0 = tail;
        (!word.is_empty()).then_some(word).ok_or(Error::Syntax)
    }

    fn name(&mut self) -> Result<&'a str, Error> {
        let word = self.word()?;
        if word.as_bytes()[0].is_ascii_digit() {
            return Err(Error::Syntax);
        }
        Ok(word)
    }

    fn number(&mut self) -> Result<u64, Error> {
        let word = self.word()?;
        if !word.bytes().all(|b| b.is_ascii_digit()) || (word.len() > 1 && word.starts_with('0')) {
            return Err(Error::Syntax);
        }
        word.parse().map_err(|_| Error::Limit)
    }

    fn node(&mut self) -> Result<(&'a str, Filter), Error> {
        self.require("(")?;
        let name = self.name()?;
        let label = if self.eat(":") {
            Some(self.name()?.to_owned())
        } else {
            None
        };
        let id = if self.eat("{") {
            if self.word()? != "id" {
                return Err(Error::Syntax);
            }
            self.require(":")?;
            let value = self.number()?;
            self.require("}")?;
            Some(value)
        } else {
            None
        };
        self.require(")")?;
        Ok((name, Filter { label, id }))
    }
}

/// Parse a read-only path of one hop or `*min..max` (1 through 16).
/// Names are case-sensitive ASCII identifiers. Only keywords and the count
/// function ignore case. WHERE and RETURN refer to the right-hand variable.
pub fn parse(input: &str) -> Result<Query, Error> {
    if input.len() > 4096 {
        return Err(Error::Limit);
    }
    if !input.is_ascii() {
        return Err(Error::Syntax);
    }
    let mut s = Input(input);
    if !s.word()?.eq_ignore_ascii_case("MATCH") {
        return Err(Error::Syntax);
    }
    let (start, from) = s.node()?;
    let reverse = s.eat("<-");
    if !reverse {
        s.require("-")?;
    }
    s.require("[")?;
    s.require(":")?;
    let role = s.name()?.to_owned();
    let (min, max) = if s.eat("*") {
        let lo = s.number()?;
        s.require("..")?;
        let hi = s.number()?;
        if lo == 0 || lo > hi {
            return Err(Error::Syntax);
        }
        if hi > MOST_HOPS.into() {
            return Err(Error::Limit);
        }
        (lo as u8, hi as u8)
    } else {
        (1, 1)
    };
    s.require("]")?;
    s.require(if reverse { "-" } else { "->" })?;
    let (end, mut to) = s.node()?;
    // Reusing a variable would require a same-occurrence constraint.
    if start == end {
        return Err(Error::Syntax);
    }
    let mut clause = s.word()?;
    if clause.eq_ignore_ascii_case("WHERE") {
        if to.id.is_some() || s.name()? != end {
            return Err(Error::Syntax);
        }
        s.require(".")?;
        if s.word()? != "id" {
            return Err(Error::Syntax);
        }
        s.require("=")?;
        to.id = Some(s.number()?);
        clause = s.word()?;
    }
    if !clause.eq_ignore_ascii_case("RETURN") {
        return Err(Error::Syntax);
    }
    let item = s.name()?;
    let output = if item.eq_ignore_ascii_case("count") && s.eat("(") {
        if s.name()? != end {
            return Err(Error::Syntax);
        }
        s.require(")")?;
        Output::Count
    } else if item != end {
        return Err(Error::Syntax);
    } else if s.eat(".") {
        if s.word()? != "id" {
            return Err(Error::Syntax);
        }
        Output::Id
    } else {
        Output::Node
    };
    if !s.0.trim().is_empty() {
        return Err(Error::Syntax);
    }
    Ok(Query {
        from,
        to,
        reverse,
        role,
        min,
        max,
        output,
    })
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::{Error, Filter, Output, Query};

    #[test]
    fn directed_match_preserves_names_and_restrictions() {
        let q = parse("MATCH (a:Label {id: 5})-[:ROLE*1..5]->(b:Label) WHERE b.id = 6 RETURN b")
            .unwrap();
        assert_eq!(
            q,
            Query {
                from: Filter {
                    label: Some("Label".into()),
                    id: Some(5)
                },
                to: Filter {
                    label: Some("Label".into()),
                    id: Some(6)
                },
                reverse: false,
                role: "ROLE".into(),
                min: 1,
                max: 5,
                output: Output::Node,
            }
        );
        let q = parse("match (x {id: 0}) <-[:used_by]- (z)\nreturn z.id").unwrap();
        assert!(q.reverse);
        assert_eq!(q.from.id, Some(0));
        assert_eq!(
            q.to,
            Filter {
                label: None,
                id: None
            }
        );
        assert_eq!(
            (q.min, q.max, q.role, q.output),
            (1, 1, "used_by".to_owned(), Output::Id)
        );
        let q =
            parse("MATCH (a)<-[:R2*16..16]-(v {id:18446744073709551615}) RETURN Count(v)").unwrap();
        assert_eq!(q.to.id, Some(u64::MAX));
        assert_eq!((q.min, q.max, q.output), (16, 16, Output::Count));
    }

    #[test]
    fn refuse_unsupported_or_ambiguous_queries() {
        for query in [
            "",
            "CREATE (a)",
            "MATCH (a)-[:R]->(b) DELETE b",
            "MATCH (a)-[:R]->(b) RETURN b; CREATE (c)",
            "MATCH (a)-[:R]->(b) RETURN b LIMIT 1",
            "MATCH (a)-[:R]->(b) RETURN count(*)",
            "MATCH (a)-[:R]->(b) RETURN a",
            "MATCH (a)-[:R]->(b) RETURN B",
            "MATCH (a)-[:R]->(a) RETURN a",
            "MATCH (a)-[:R]->(b) WHERE a.id=1 RETURN b",
            "MATCH (a)-[:R]->(b {id:2}) WHERE b.id=1 RETURN b",
            "MATCH (a)-[:R]->(b) WHERE b.id=7RETURN b",
            "MATCH (a)-[:R]->(b) RETURN b.name",
            "MATCH (a {id:-1})-[:R]->(b) RETURN b",
            "MATCH (a {id:1.5})-[:R]->(b) RETURN b",
            "MATCH (a:9)-[:R]->(b) RETURN b",
            "MATCH (a)<-[:R]->(b) RETURN b",
            "MATCH (a)-[:R]-(b) RETURN b",
            "MATCH (a)-[:R]->() RETURN b",
            "MATCH (a)-[:R]->(b) RETURN b // x",
        ] {
            assert_eq!(parse(query), Err(Error::Syntax), "{query}");
        }
        for role in [
            "", "3", "R|S", "R*", "R*2", "R*1..", "R*..2", "R*2..1", "R*0..3",
        ] {
            assert_eq!(
                parse(&format!("MATCH (a)-[:{role}]->(b) RETURN b")),
                Err(Error::Syntax),
                "{role}"
            );
        }
    }

    #[test]
    fn refuse_excess_before_narrowing() {
        for q in [
            "MATCH (a)-[:R*1..17]->(b) RETURN b",
            "MATCH (a)-[:R*1..257]->(b) RETURN b",
            "MATCH (a {id:18446744073709551616})-[:R]->(b) RETURN b",
            &"a".repeat(4097),
        ] {
            assert_eq!(parse(q), Err(Error::Limit));
        }
    }
}
