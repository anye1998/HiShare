#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Row {
    pub time: String,
    pub dir: String,
    pub peer: String,
    pub result: String,
    pub count: String,
    pub size: String,
    pub elapsed: String,
    pub speed: String,
    pub files: String,
    pub note: String,
    pub is_send: bool,
    pub ok: bool,
}

pub fn parse(text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 10 || cols[0].starts_with("时间") {
            continue;
        }
        let is_send = cols[1] != "接收";
        let ok = cols[3] == "成功";
        rows.push(Row {
            time: cols[0].to_string(),
            dir: if is_send { "发送".to_string() } else { "接收".to_string() },
            peer: cols[2].to_string(),
            result: cols[3].to_string(),
            count: cols[4].to_string(),
            size: cols[5].to_string(),
            elapsed: cols[6].to_string(),
            speed: cols[7].to_string(),
            files: cols[8].to_string(),
            note: cols[9].to_string(),
            is_send,
            ok,
        });
    }
    rows.reverse();
    rows
}

pub fn load() -> Vec<Row> {
    match std::fs::read_to_string(crate::history::log_file()) {
        Ok(text) => parse(&text),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_log_newest_first() {
        let text = "时间\t方向\t设备\t结果\t文件数\t大小\t耗时\t速度\t文件列表\t备注\n\
2026-12-28 10:00:00\t发送\t手机A\t成功\t2 个\t1.0 MB\t1.0 s\t1.0 MB/s\ta.jpg; b.jpg\t\n\
2026-12-28 10:05:00\t接收\t192.168.1.9:88\t失败\t1 个\t0 B\t0.0 s\t0.0 MB/s\tx.txt\t对端取消\n";
        let rows = parse(text);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].dir, "接收");
        assert!(!rows[0].ok);
        assert!(rows[1].is_send);
        assert_eq!(rows[1].peer, "手机A");
    }

    #[test]
    fn ignores_header_and_short_lines() {
        assert!(parse("garbage\n时间\t方向\n").is_empty());
    }
}