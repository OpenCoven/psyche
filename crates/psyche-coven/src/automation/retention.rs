use super::{Error, Result};

fn days(line: &str, label: &str) -> Result<u32> {
    let digits = line
        .strip_prefix(label)
        .and_then(|v| v.strip_suffix(" days"))
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .ok_or(Error::Grant)?;
    digits.parse().map_err(|_| Error::Grant)
}

pub(super) fn report(input: &str) -> Result<String> {
    let mut lines = input.lines();
    lines
        .next()
        .and_then(|line| line.strip_prefix("Project: "))
        .filter(|name| !name.trim().is_empty())
        .ok_or(Error::Grant)?;
    let required = days(lines.next().ok_or(Error::Grant)?, "Required retention: ")?;
    let configured = days(lines.next().ok_or(Error::Grant)?, "Configured retention: ")?;
    if lines.next().is_some() {
        return Err(Error::Grant);
    }
    let gap = required.saturating_sub(configured);
    Ok(format!(
        "Required retention: {required} days\nConfigured retention: {configured} days\nRetention shortfall: {gap} days\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_report_has_stable_bytes() {
        let text = "Project: Example\nRequired retention: 30 days\nConfigured retention: 21 days\n";
        assert_eq!(
            report(text).unwrap(),
            "Required retention: 30 days\nConfigured retention: 21 days\nRetention shortfall: 9 days\n"
        );
        assert!(
            report(&text.replace("21 days", "35 days"))
                .unwrap()
                .ends_with("shortfall: 0 days\n")
        );
        for invalid in [
            text.replace("21 days", "-1 days"),
            text.replace("30 days", "4294967296 days"),
            format!("{text}Required retention: 0 days"),
            text.replace("Configured retention:", "Required retention:"),
        ] {
            assert!(report(&invalid).is_err());
        }
    }
}
