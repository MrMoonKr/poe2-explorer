//! `.tmd` tile objects: the models and doodads a tile stands in itself, beside its mesh (`Art/...`) or its `.tdt`
//! (`Metadata/...`). Only the text form (`version 8`) is read; the binary form some `Metadata` tiles keep is not.
//!
//! A line: subtile x and y, whether an exact spot follows, then that spot's x and y, its height (up is negative), the
//! angle about the up axis, the turn as a quaternion x y z w, a flag, the scale, then the quoted `.ao`, name, `.fmt` and
//! stub object, and sometimes a number after.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct TmdFile {
    pub version: u32,
    pub objects: Vec<TileObject>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TileObject {
    /// The subtile it stands in, from the tile's south-west corner; one just outside the tile counts below zero.
    pub subtile: [i32; 2],
    /// The exact spot in world units from the tile's south-west corner, where the line gives one.
    pub spot: Option<[f32; 2]>,
    pub height: f32,
    pub radians: f32,
    pub turn: [f32; 4],
    pub flag: bool,
    pub scale: f32,
    pub ao: String,
    pub name: String,
    pub fmt: String,
    pub stub: String,
}

/// The words of a line, a quoted string (quotes dropped, possibly empty) as one word.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            out.push(chars.by_ref().take_while(|&c| c != '"').collect());
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek().filter(|c| !c.is_whitespace()) {
                word.push(c);
                chars.next();
            }
            out.push(word);
        }
    }
    out
}

fn object(line: &str) -> Result<TileObject, String> {
    let w = words(line);
    let number = |i: usize| -> Result<f32, String> { w.get(i).and_then(|v| v.parse::<f32>().ok()).ok_or_else(|| format!("word {} of {line:?} is not a number", i + 1)) };
    let whole = |i: usize| -> Result<i32, String> { w.get(i).and_then(|v| v.parse::<i32>().ok()).ok_or_else(|| format!("word {} of {line:?} is not a whole number", i + 1)) };
    let subtile = [whole(0)?, whole(1)?];
    let exact = whole(2)? != 0;
    let mut at = 3;
    let spot = if exact {
        at += 2;
        Some([number(3)?, number(4)?])
    } else {
        None
    };
    let text = |i: usize| w.get(i).cloned().ok_or_else(|| format!("{line:?} ends before its names"));
    Ok(TileObject {
        subtile,
        spot,
        height: number(at)?,
        radians: number(at + 1)?,
        turn: [number(at + 2)?, number(at + 3)?, number(at + 4)?, number(at + 5)?],
        flag: number(at + 6)? != 0.0,
        scale: number(at + 7)?,
        ao: text(at + 8)?,
        name: text(at + 9)?,
        fmt: text(at + 10)?,
        stub: text(at + 11)?,
    })
}

pub fn parse(text: &str) -> Result<TmdFile, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//"));
    let first = lines.next().ok_or("the file is empty")?;
    let version = first.strip_prefix("version").and_then(|v| v.trim().parse().ok()).ok_or_else(|| format!("{first:?} is not a version line"))?;
    let objects = lines.map(object).collect::<Result<_, _>>()?;
    Ok(TmdFile { version, objects })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_objects_with_and_without_an_exact_spot() {
        let text = "version 8\r\n24 25 1 264.41 271.785 -5.68434e-14 0 -0 0 0 1 0 1 \"\" \"ruins09\" \"Art/x/ruins09.fmt\" \"Metadata/MiscellaneousObjects/DoodadNoBlocking\"\r\n14 15 0 -115 -1.25 0 0 -0.58 0.81 1 0.75 \"Metadata/a.ao\" \"\" \"\" \"Metadata/MiscellaneousObjects/Doodad\" 0\r\n";
        let f = parse(text).unwrap();
        assert_eq!(f.version, 8);
        let [a, b] = [&f.objects[0], &f.objects[1]];
        assert_eq!((a.subtile, a.spot, a.turn, a.scale), ([24, 25], Some([264.41, 271.785]), [-0.0, 0.0, 0.0, 1.0], 1.0));
        assert_eq!((a.ao.as_str(), a.name.as_str(), a.fmt.as_str()), ("", "ruins09", "Art/x/ruins09.fmt"));
        assert_eq!((b.spot, b.height, b.radians, b.flag, b.scale), (None, -115.0, -1.25, true, 0.75));
        assert_eq!((b.ao.as_str(), b.fmt.as_str()), ("Metadata/a.ao", ""));
    }

    #[test]
    fn a_tile_with_no_objects_is_its_version_alone() {
        assert!(parse("version 8\n").unwrap().objects.is_empty());
        // An object just past the tile's west edge.
        let past = parse("version 8\n-1 37 1 -0.87 409.3 -540 0 0 0 0 1 0 1 \"a.ao\" \"\" \"\" \"stub\"\n").unwrap();
        assert_eq!(past.objects[0].subtile, [-1, 37]);
        assert!(parse("\u{5}\0\0\0").is_err());
    }
}
