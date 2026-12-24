//! 一次出击的伤害统计。缺失成员不能被当成零伤害参与分母。

#[derive(Debug, PartialEq, Eq)]
pub struct DamageSummary {
    pub recorded: u64,
    pub total: Option<u64>,
    pub shares_permille: Vec<Option<u16>>,
}

/// 对齐到千分之一，按最大余数法处理尾差，保证显示值之和恰好为 100.0%。
pub fn summarize_damage(players: &[Option<u32>]) -> DamageSummary {
    let recorded = players.iter().flatten().map(|&n| u64::from(n)).sum::<u64>();
    let total = (!players.is_empty() && players.iter().all(Option::is_some)).then_some(recorded);
    let mut shares = vec![None; players.len()];
    if let Some(total) = total.filter(|&n| n != 0) {
        let mut remainders = Vec::with_capacity(players.len());
        let mut remaining = 1000;
        for (index, value) in players.iter().enumerate() {
            let scaled = u64::from(value.unwrap_or_default()) * 1000;
            shares[index] = Some((scaled / total) as u16);
            remaining -= (scaled / total) as usize;
            remainders.push((scaled % total, index));
        }
        remainders.sort_by_key(|&(rest, _)| std::cmp::Reverse(rest));
        for (_, index) in remainders.into_iter().take(remaining) {
            shares[index] = shares[index].map(|share| share + 1);
        }
    }
    DamageSummary {
        recorded,
        total,
        shares_permille: shares,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_zero_are_distinct() {
        let partial = summarize_damage(&[Some(0), Some(200), None]);
        assert_eq!(partial.recorded, 200);
        assert_eq!(partial.total, None);
        assert_eq!(partial.shares_permille, vec![None; 3]);
        let none = summarize_damage(&[Some(0), Some(0)]);
        assert_eq!(none.total, Some(0));
        assert_eq!(none.shares_permille, vec![None; 2]);
        assert_eq!(
            summarize_damage(&[Some(1), Some(0)]).shares_permille,
            [Some(1000), Some(0)]
        );
    }

    #[test]
    fn shares_are_exact_even_for_large_or_equal_values() {
        let summary = summarize_damage(&[Some(u32::MAX); 3]);
        assert_eq!(summary.total, Some(u64::from(u32::MAX) * 3));
        assert_eq!(summary.shares_permille, [Some(334), Some(333), Some(333)]);
        assert_eq!(summarize_damage(&[Some(12)]).shares_permille, [Some(1000)]);
        assert_eq!(
            summarize_damage(&[Some(1), Some(5), Some(1)]).shares_permille,
            [Some(143), Some(714), Some(143)]
        );
    }
}
