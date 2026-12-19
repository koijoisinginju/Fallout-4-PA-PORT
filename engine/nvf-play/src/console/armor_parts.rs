//! Direct player-console request; this parser cannot resolve or create items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArmorPartCommand {
    List,
    Add(String),
}
pub(super) fn parse(line:&str) -> Option<Result<ArmorPartCommand,&'static str>> {
    let mut words=line.split_ascii_whitespace();
    let head=words.next()?;
    if head.eq_ignore_ascii_case("f4palist") {
        return Some(if words.next().is_none() {Ok(ArmorPartCommand::List)}
            else {Err("Usage: f4palist (no arguments)")});
    }
    if head.eq_ignore_ascii_case("f4paadd") {
        return Some(match (words.next(),words.next()) {
            (Some(key),None) if key.len()<=120 && !key.contains(';') =>
                Ok(ArmorPartCommand::Add(key.into())),
            _=>Err("Usage: f4paadd <exact key from f4palist> (one part, no count)"),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_arity_is_one_exact_key_never_a_batch_or_quantity() {
        assert_eq!(parse("  F4PALIST  "),Some(Ok(ArmorPartCommand::List)));
        assert_eq!(parse("F4PAADD Fallout4.esm:154ABD"),Some(Ok(ArmorPartCommand::Add("Fallout4.esm:154ABD".into()))));
        for input in ["f4paadd","f4paadd fallout4.esm:154abd 10","f4palist anything","f4paadd fallout4.esm:154abd;f4palist"] {
            assert!(matches!(parse(input),Some(Err(_))),"{input}");
        }
        assert!(parse("player.f4paadd fallout4.esm:154abd").is_none());
    }
}
