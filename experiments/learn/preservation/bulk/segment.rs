        // Reuse the largest allocation as the backing of the sealed segment.
        // Keep the directory and every original object offset intact.
        let (header, total) = directory(&sizes);
        let id = pin(&header);
        let largest=sizes.iter().enumerate().max_by_key(|(_,(_,n))|*n).map(|(i,_)|i);
        let mut objects=objects;
        let mut bytes=largest.map(|i|std::mem::take(&mut objects[i].1)).unwrap_or_default();
        if bytes.len()>=1_048_576 {
            eprintln!("seal objects={} body={} capacity={} total={}",objects.len(),bytes.len(),bytes.capacity(),total);
        }
        let old=bytes.len();
        bytes.reserve_exact(total-old);
        bytes.resize(total,0);
        if let Some(i)=largest {
            let start=header.len()+sizes[..i].iter().map(|(_,n)|n.next_multiple_of(WORD)).sum::<usize>();
            bytes.copy_within(0..old,start);
        }
        bytes[..header.len()].copy_from_slice(&header);
        let mut pos=header.len();
        for (i,(_,body)) in objects.into_iter().enumerate(){
            let end=pos+sizes[i].1;
            if Some(i)!=largest{bytes[pos..end].copy_from_slice(&body);}
            pos=end.next_multiple_of(WORD);
            bytes[end..pos].fill(0);
        }
        assert_eq!(pos,total);
        Self{pin:id,bytes}
