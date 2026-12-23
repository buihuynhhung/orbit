//! A temporary clipboard operation needs every advertised content format.
pub type Items = Vec<(u32, Vec<u8>)>;

pub fn collect_formats(
    formats: Vec<u32>,
    limit: usize,
    mut read: impl FnMut(u32) -> Option<Vec<u8>>,
) -> Option<Items> {
    let mut remaining = limit;
    formats
        .into_iter()
        .map(|format| {
            let data = read(format)?;
            remaining = remaining.checked_sub(data.len())?;
            Some((format, data))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_is_valid_but_incomplete_or_oversized_is_not() {
        assert_eq!(collect_formats(vec![], 0, |_| None), Some(vec![]));
        assert_eq!(
            collect_formats(vec![1, 2], 5, |f| (f == 1).then(|| vec![1])),
            None
        );
        assert_eq!(collect_formats(vec![1, 2], 5, |_| Some(vec![1; 3])), None);
        let plain = b"hello".to_vec();
        let rich = b"<b>hello</b>".to_vec();
        let saved = collect_formats(vec![1, 2], plain.len() + rich.len(), |f| {
            Some(if f == 1 { plain.clone() } else { rich.clone() })
        });
        assert_eq!(saved, Some(vec![(1, plain), (2, rich)]));
    }
}
