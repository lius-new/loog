//! Decode a line-oriented event stream without allocating field names.
use std::io::{self, BufRead};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum Category {
    Accepted,
    Rejected,
    Delayed,
}

impl FromStr for Category {
    type Err = ParseError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "accepted" => Ok(Self::Accepted),
            "rejected" => Ok(Self::Rejected),
            "delayed" => Ok(Self::Delayed),
            _ => Err(ParseError::Category),
        }
    }
}

#[derive(Debug, PartialEq)]
enum ParseError {
    MissingField,
    Category,
    Count,
}

#[derive(Debug)]
struct Event<'a> {
    region: &'a str,
    category: Category,
    count: u32,
}

fn decode(line: &str) -> Result<Event<'_>, ParseError> {
    let mut fields = line.split('\t');
    let region = fields.next().ok_or(ParseError::MissingField)?;
    let category = fields.next().ok_or(ParseError::MissingField)?.parse()?;
    let count = fields.next().ok_or(ParseError::MissingField)?
        .parse::<u32>().map_err(|_| ParseError::Count)?;
    if fields.next().is_some() { return Err(ParseError::Count); }
    Ok(Event { region, category, count })
}

#[derive(Default, Debug)]
struct Totals {
    accepted: u64,
    rejected: u64,
    delayed: u64,
}

impl Totals {
    fn consume(&mut self, event: &Event<'_>) {
        let target = match event.category {
            Category::Accepted => &mut self.accepted,
            Category::Rejected => &mut self.rejected,
            Category::Delayed => &mut self.delayed,
        };
        *target += u64::from(event.count);
    }
}

fn report<R: BufRead>(reader: R) -> io::Result<Totals> {
    let mut totals = Totals::default();
    for (index, line) in reader.lines().enumerate() {
        let line = line?;
        match decode(&line) {
            Ok(event) => {
                eprintln!("{}: {} ({:?})", index + 1, event.region, event.category);
                totals.consume(&event);
            }
            Err(error) => eprintln!("Skipping line {}: {error:?}", index + 1),
        }
    }
    Ok(totals)
}

fn main() -> io::Result<()> {
    let example = "北仓\taccepted\t12\nSouth\tdelayed\t2\nSouth\trejected\t1\n";
    println!("{:#?}", report(example.as_bytes())?);
    Ok(())
}
