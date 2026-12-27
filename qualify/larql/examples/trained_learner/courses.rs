//! The texts, and what is different about each line of learning.
use super::{
    plan::{Plan, Weights},
    reference::Course,
};
use crate::model::Model;

/// Instructions for a pump, which is not what the model was trained on. The
/// rates and limits of the learner were set before either text was run, and not
/// changed since.
pub const NOTES: [usize; 180] = [
    464, 8901, 468, 734, 41843, 13, 383, 287, 1616, 22580, 8781, 1660, 656, 262, 6873, 290, 262,
    16615, 22580, 8781, 1660, 503, 286, 262, 6873, 13, 7413, 345, 923, 262, 8901, 11, 1280, 262,
    287, 1616, 22580, 290, 1969, 262, 16615, 22580, 13, 6822, 262, 18266, 13, 1002, 262, 18266,
    2523, 1342, 621, 734, 9210, 11, 4043, 1566, 262, 6873, 318, 1336, 13, 1649, 262, 18266, 2523,
    734, 9210, 11, 1280, 262, 16615, 22580, 6364, 13, 1002, 262, 8901, 1838, 257, 7812, 7838, 11,
    1969, 262, 16615, 22580, 11, 2245, 262, 8901, 290, 2198, 262, 8106, 13, 317, 11841, 8106, 8781,
    1633, 656, 262, 8901, 13, 5985, 262, 8106, 11, 1969, 262, 14782, 290, 923, 262, 8901, 757, 13,
    3887, 1227, 11, 2245, 262, 8901, 11, 1969, 262, 287, 1616, 22580, 11, 1280, 262, 14782, 290,
    1309, 262, 1660, 503, 286, 262, 6873, 13, 3244, 3424, 262, 8106, 11, 2198, 262, 18266, 290,
    1969, 262, 14782, 13, 7236, 1280, 262, 14782, 981, 262, 8901, 318, 2491, 13, 7236, 1969, 262,
    287, 1616, 22580, 981, 262, 16615, 22580, 318, 1280, 13,
];
/// A story of the kind that the model was trained on.
pub const STORY: [usize; 194] = [
    7454, 2402, 257, 640, 612, 373, 257, 1310, 8848, 3706, 25149, 13, 25149, 5615, 287, 257, 1402,
    4171, 15489, 351, 281, 1468, 27762, 3706, 37307, 13, 3887, 1110, 25149, 1965, 37307, 11, 366,
    6090, 314, 467, 503, 284, 262, 1263, 5417, 1701, 37307, 531, 11, 366, 3673, 1865, 11, 1310,
    25149, 13, 3274, 345, 1276, 2193, 284, 1210, 287, 262, 2344, 526, 1406, 25149, 1816, 284, 262,
    2266, 36675, 290, 2900, 13, 383, 2344, 7121, 683, 290, 339, 2277, 262, 2266, 36675, 13, 25149,
    373, 6507, 13, 37307, 531, 11, 366, 23433, 757, 11, 1310, 25149, 526, 25149, 1816, 284, 262,
    2266, 36675, 290, 2900, 757, 13, 770, 640, 339, 750, 407, 2277, 262, 2266, 36675, 13, 37307,
    373, 3772, 13, 383, 1306, 1110, 262, 2344, 373, 1913, 290, 257, 1402, 22045, 373, 2626, 1474,
    262, 2266, 36675, 13, 25149, 1816, 503, 11, 2900, 287, 262, 2344, 290, 1718, 262, 22045, 1363,
    13, 366, 10449, 345, 11, 1310, 25149, 553, 531, 262, 22045, 13, 37307, 13541, 290, 531, 11,
    366, 3844, 345, 460, 467, 503, 284, 262, 1263, 5417, 526, 843, 25149, 1816, 503, 284, 262,
    1263, 5417, 351, 37307, 290, 262, 22045, 13,
];
/// The tick at which one course hears another token, and which.
pub const MISHEARD_AT: usize = 40;
const MISHEARD: usize = 640;
/// How long that course goes on before it is corrected.
pub const HEARD: usize = 80;
/// The tick at which one course has a part that gives nothing.
pub const SILENCED_AT: usize = 90;

pub const MAIN: &str = "main";
pub const WRONG: &str = "misheard";
pub const RIGHT: &str = "corrected";
pub const OTHER: &str = "silenced";

/// A text that fits the model. The trained ones have every token.
pub fn fitting(model: &Model, text: &[usize]) -> Vec<usize> {
    let known = model.shape().vocabulary;
    text.iter().map(|token| token % known).collect()
}
pub fn course(model: &Model, plan: &Plan, name: &str) -> Result<Course, String> {
    let mut course = Course {
        tokens: fitting(model, &NOTES),
        base: Weights::trained(plan),
        silenced: None,
    };
    match name {
        MAIN | RIGHT => {}
        WRONG => course.tokens[MISHEARD_AT] = MISHEARD,
        OTHER => course.silenced = Some((SILENCED_AT, plan.layers / 2)),
        _ => return Err(format!("there is no course {name}")),
    }
    Ok(course)
}
