//! Just enough CSV for the trackers: quoted fields, and columns found by name.

/// Reads the named columns of every row, in the order given.
pub fn read_table<const N: usize>(text: &str, columns: [&str; N]) -> Result<Vec<[String; N]>, String> {
    let mut rows = parse(text).into_iter();
    let head = rows.next().ok_or("the table is empty")?;
    let mut at = [0; N];
    for (place, name) in at.iter_mut().zip(columns) {
        *place = head.iter().position(|h| h == name).ok_or(format!("no column named {name}"))?;
    }
    rows.map(|row| {
        if row.len() != head.len() {
            return Err(format!("wrong number of fields in row {row:?}"));
        }
        Ok(at.map(|i| row[i].clone()))
    })
    .collect()
}

fn parse(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\r' if !quoted => {}
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Nanoseconds in a limit such as `16 ms` or `3.5 s`, or `None` for other units.
pub fn duration(text: &str) -> Option<f64> {
    let (number, unit) = text.split_once(' ')?;
    let scale = match unit {
        "ms" => 1e6,
        "s" => 1e9,
        _ => return None,
    };
    number.parse::<f64>().ok().map(|n| n * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_fields_and_picks_columns() {
        let text = "id,what,limit\r\nL-01,\"a, \"\"b\"\"\nc\",5 ms\r\nL-02,,1 s";
        let rows = read_table(text, ["limit", "what"]).unwrap();
        assert_eq!(rows, [["5 ms", "a, \"b\"\nc"], ["1 s", ""]]);
    }

    #[test]
    fn reports_bad_tables() {
        assert!(read_table("id\nx", ["limit"]).is_err());
        assert!(read_table("id,limit\nx", ["limit"]).is_err());
        assert!(read_table("", ["id"]).is_err());
    }

    #[test]
    fn reads_only_times() {
        assert_eq!(duration("3.5 s"), Some(3.5e9));
        assert_eq!(duration("16 ms"), Some(16e6));
        assert_eq!((duration("120 MB"), duration("0"), duration("1 frame")), (None, None, None));
    }
}
