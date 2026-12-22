//! Which Postgres of a Debian or Ubuntu system is used, from the list `pg_lsclusters` prints.

// Only Linux uses it, but its rules are plain and tested on both systems.
#![cfg_attr(not(unix), allow(dead_code))]

use std::cmp::Reverse;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cluster {
    /// `16`, or `9.6` as numbers, so that 9 is older than 16.
    version: Vec<u32>,
    port: u16,
    online: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    NotFound,
    NotRunning,
}

/// Reads `pg_lsclusters -h`: version, name, port, status and more in columns. A line that is
/// something else is passed over.
pub(crate) fn read(list: &str) -> Vec<Cluster> {
    list.lines().filter_map(line).collect()
}

fn line(line: &str) -> Option<Cluster> {
    let mut columns = line.split_whitespace();
    let version: Result<Vec<u32>, _> = columns.next()?.split('.').map(str::parse).collect();
    let _name = columns.next()?;
    Some(Cluster {
        version: version.ok()?,
        port: columns.next()?.parse().ok()?,
        // "online,recovery" is a copy of another one and cannot be written to.
        online: columns.next()? == "online",
    })
}

/// The port of the cluster at `wanted`, which holds our data already, else of the newest one that
/// runs. Another one is never taken instead of a wanted one: the data would seem lost.
pub(crate) fn choose(clusters: &[Cluster], wanted: Option<u16>) -> Result<u16, Refusal> {
    let fitting: Vec<&Cluster> = clusters
        .iter()
        .filter(|cluster| wanted.is_none_or(|port| cluster.port == port))
        .collect();
    if fitting.is_empty() {
        return Err(Refusal::NotFound);
    }
    fitting
        .into_iter()
        .filter(|cluster| cluster.online)
        .max_by_key(|cluster| (cluster.version.clone(), Reverse(cluster.port)))
        .map(|cluster| cluster.port)
        .ok_or(Refusal::NotRunning)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "\
9.6 main    5433 online          postgres /var/lib/postgresql/9.6/main /var/log/a.log
16  main    5432 online          postgres /var/lib/postgresql/16/main  /var/log/b.log
17  main    5434 down            postgres /var/lib/postgresql/17/main  /var/log/c.log
17  copy    5435 online,recovery postgres /var/lib/postgresql/17/copy  /var/log/d.log
";

    #[test]
    fn the_newest_running_one_is_taken() {
        let clusters = read(LIST);
        assert_eq!(clusters.len(), 4);
        assert_eq!(choose(&clusters, None), Ok(5432));
    }

    #[test]
    fn a_wanted_one_is_never_exchanged() {
        let clusters = read(LIST);
        assert_eq!(choose(&clusters, Some(5433)), Ok(5433));
        assert_eq!(choose(&clusters, Some(5434)), Err(Refusal::NotRunning));
        assert_eq!(choose(&clusters, Some(5435)), Err(Refusal::NotRunning));
        assert_eq!(choose(&clusters, Some(5499)), Err(Refusal::NotFound));
    }

    #[test]
    fn nothing_there_and_nothing_running_differ() {
        assert_eq!(choose(&read(""), None), Err(Refusal::NotFound));
        assert_eq!(choose(&read("x y z\n"), None), Err(Refusal::NotFound));
        let down = read("16 main 5432 down postgres\n");
        assert_eq!(choose(&down, None), Err(Refusal::NotRunning));
    }
}
