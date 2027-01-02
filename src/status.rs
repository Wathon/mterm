//! What programs say about their work, such as a coding agent that waits for you.
//!
//! They use the Program Status Protocol (OSC 7501), revision 0.4:
//! https://www.superlogical.com/rex/docs/build/program-status

use std::time::Instant;

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};

/// The answer for a program that asks whether mterm knows this protocol. It holds nothing that a
/// program said, so no program can use it to type something for you.
pub const ANSWER: &str = "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";

/// The longest message, with the two bytes before it and the two after it.
const LONGEST: usize = 4096;
/// How many records a pane keeps.
const MOST_RECORDS: usize = 64;

const BASE64: GeneralPurpose =
    GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent));

/// From the least to the most urgent. A tab shows the most urgent one in it, as in iTerm2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Nothing to do. This is not shown.
    Idle,
    Working,
    Done,
    Error,
    /// It cannot go on without you. The protocol calls this "blocked".
    Waiting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Approval,
    Answer,
    Login,
}

/// What a program last said about one of its jobs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Empty for the program itself. `build/test` is a part of `build`, which is a part of the
    /// program.
    id: String,
    pub state: State,
    kind: Option<Kind>,
    progress: Option<u8>,
    /// A fixed name for the program, such as `claude-code`.
    app: Option<String>,
    title: Option<String>,
    /// One line about what it does or waits for.
    message: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    /// A program asks whether we know this protocol.
    Question,
    Report(Record),
    /// Forget a job and its parts, or everything if this is empty.
    Clear(String),
    /// The shell is ready for a new command, so the programs before it have ended.
    Prompt,
    /// The terminal starts again from the beginning.
    Reset,
}

/// Finds these messages in everything that programs print. One can arrive in several pieces.
#[derive(Default)]
pub struct Ear {
    after: After,
    heard: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
enum After {
    #[default]
    Text,
    Escape,
    /// We are in a message to the terminal. It starts with ESC ] and ends with BEL or ESC \.
    Start,
    EscapeInMessage,
}

impl Ear {
    pub fn listen(&mut self, printed: &[u8], mut tell: impl FnMut(Message)) {
        for &byte in printed {
            self.after = match (self.after, byte) {
                (After::Text, _) if byte != b'\x1b' => After::Text,
                (After::Start, b'\x07') | (After::EscapeInMessage, b'\\') => {
                    if let Some(message) = understand(&self.heard) {
                        tell(message);
                    }
                    After::Text
                }
                (After::Start, b'\x1b') => After::EscapeInMessage,
                (After::Start, b'\x18' | b'\x1a') => After::Text, // taken back
                (After::Start, _) => {
                    if self.heard.len() < LONGEST {
                        self.heard.push(byte);
                    }
                    After::Start
                }
                (_, b'\x1b') => After::Escape,
                (_, b']') => {
                    self.heard.clear();
                    After::Start
                }
                (_, b'c') => {
                    tell(Message::Reset);
                    After::Text
                }
                _ => After::Text,
            };
        }
    }
}

fn understand(heard: &[u8]) -> Option<Message> {
    // Some shells mark their prompts with this.
    if heard == b"133;A" || heard.starts_with(b"133;A;") {
        return Some(Message::Prompt);
    }
    match heard.strip_prefix(b"7501;")? {
        b"?" => Some(Message::Question),
        report if heard.len() + 4 <= LONGEST => read(report),
        _ => None,
    }
}

/// Read a report. The protocol says when to skip a part of it, and when all of it.
fn read(report: &[u8]) -> Option<Message> {
    let (mut state, mut id, mut kind, mut progress) = (None, None, None, None);
    let (mut app, mut title, mut message) = (None, None, None);
    for pair in report.split(|byte| *byte == b':') {
        let Some(middle) = pair.iter().position(|byte| *byte == b'=') else { continue };
        let (key, value) = (pair[..middle].trim_ascii(), pair[middle + 1..].trim_ascii());
        if key.len() > 16 {
            return None;
        }
        let Ok(value) = str::from_utf8(value) else { continue };
        if !value.chars().all(|c| c.is_ascii_alphanumeric() || "_.,+/=-".contains(c)) {
            continue;
        }
        match key {
            b"state" => state = Some(value),
            b"id" => id = Some(value),
            b"kind" => kind = Some(value),
            b"progress" => progress = Some(value),
            b"app" => app = Some(value),
            b"title" => title = Some(value),
            b"msg" => message = Some(value),
            _ => {} // from a later version of the protocol
        }
    }

    let is_name = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.+-".contains(c));
    let is_id = |id: &str| id.len() <= 128 && id.split('/').count() <= 8 && id.split('/').all(|part| part.len() <= 32 && is_name(part));
    if id.is_some_and(|id| !is_id(id)) || app.is_some_and(|app| app.len() > 32) {
        return None;
    }
    let id = id.unwrap_or_default().to_owned();
    let (title, message) = (text(title, 256, 192)?, text(message, 2732, 2048)?);
    let state = match state? {
        "idle" => State::Idle,
        "working" => State::Working,
        "done" => State::Done,
        "error" => State::Error,
        "blocked" => State::Waiting,
        "clear" => return Some(Message::Clear(id)),
        _ => return None,
    };
    let kind = match kind.filter(|_| state == State::Waiting) {
        Some("permission") => Some(Kind::Approval),
        Some("question") => Some(Kind::Answer),
        Some("auth") => Some(Kind::Login),
        _ => None,
    };
    let progress = progress.filter(|p| matches!(state, State::Working | State::Waiting) && p.bytes().all(|b| b.is_ascii_digit()));
    let progress = progress.and_then(|p| p.parse().ok()).filter(|p| *p <= 100);
    let app = app.filter(|app| is_name(app)).map(str::to_owned);
    Some(Message::Report(Record { id, state, kind, progress, app, title, message }))
}

/// Decode a text. The outer None means that the whole report is bad.
fn text(value: Option<&str>, longest: usize, longest_decoded: usize) -> Option<Option<String>> {
    let Some(value) = value else { return Some(None) };
    if value.len() > longest {
        return None;
    }
    let text = String::from_utf8(BASE64.decode(value).ok()?).ok()?;
    if text.len() > longest_decoded || text.contains(char::is_control) {
        return None;
    }
    Some(Some(visible(&text)).filter(|text| !text.trim().is_empty()))
}

/// Whether you cannot see a character, or it turns text around. With these, a program could make a
/// text look as if it said something else.
pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}')
        || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

/// Leave out such characters.
pub fn visible(text: &str) -> String {
    text.chars().filter(|c| !hidden(*c)).collect()
}

impl Record {
    /// For the tab, in one or two short words.
    pub fn word(&self) -> String {
        let word = match self.state {
            State::Idle => "idle",
            State::Working => "working",
            State::Done => "done",
            State::Error => "error",
            State::Waiting => "waiting",
        };
        self.progress.map_or_else(|| word.to_owned(), |progress| format!("{word} {progress}%"))
    }

    /// For a longer message, after the name of the program.
    pub fn sentence(&self) -> &'static str {
        match (self.state, self.kind) {
            (State::Idle, _) => "is idle",
            (State::Working, _) => "is working",
            (State::Done, _) => "is done",
            (State::Error, _) => "stopped with an error",
            (State::Waiting, Some(Kind::Approval)) => "is waiting for your approval",
            (State::Waiting, Some(Kind::Answer)) => "is waiting for your answer",
            (State::Waiting, Some(Kind::Login)) => "is waiting for a login",
            (State::Waiting, None) => "is waiting for you",
        }
    }

    /// What more it said: which part of the work this is about, and its message.
    pub fn details(&self) -> Option<String> {
        let part = self.title.as_deref().or_else(|| self.id.rsplit('/').next().filter(|part| !part.is_empty()));
        match (part, self.message.as_deref()) {
            (Some(part), Some(message)) => Some(format!("{part}: {message}")),
            (part, message) => part.or(message).map(str::to_owned),
        }
    }

    pub fn needs_you(&self) -> bool {
        self.state > State::Working
    }

    /// This stays after the program has ended, until you have seen it.
    fn is_finished(&self) -> bool {
        matches!(self.state, State::Done | State::Error)
    }
}

/// What the programs in one pane said. The thread that reads from them keeps this up to date, so
/// that a flood of messages does not pile up anywhere.
#[derive(Default)]
pub struct Status {
    /// The newest is the last. Each comes with the process group that was in front of the shell
    /// at that time, or None for the shell itself.
    records: Vec<(Record, Option<u32>)>,
    /// Whether the main loop has yet to look at a change.
    pub changed: bool,
    /// Since when a program needs you without you having been told.
    pub news: Option<Instant>,
}

impl Status {
    /// Take in a message. `front` finds what is in front of the shell now. The answer is whether
    /// to tell the main loop, which one time is enough for.
    pub fn hear(&mut self, message: Message, front: impl FnOnce() -> Option<u32>) -> bool {
        let changed = match message {
            Message::Question => false,
            Message::Report(record) => self.report(record, front()),
            Message::Clear(id) => self.clear(&id),
            Message::Prompt => self.keep(|record, _| record.is_finished()),
            Message::Reset => self.clear(""),
        };
        changed && !std::mem::replace(&mut self.changed, true)
    }

    /// A report takes the place of the one before it about the same job. The answer is whether
    /// it says something else.
    fn report(&mut self, record: Record, front: Option<u32>) -> bool {
        let same = self.records.iter().position(|(old, _)| old.id == record.id);
        let before = same.map(|at| self.records.remove(at).0);
        if self.records.len() == MOST_RECORDS {
            self.records.remove(0);
        }
        let changed = before.as_ref() != Some(&record);
        if changed && record.needs_you() {
            self.news = Some(Instant::now());
        }
        self.records.push((record, front));
        changed
    }

    /// Forget a job and its parts, or everything if the id is empty.
    fn clear(&mut self, id: &str) -> bool {
        self.keep(|record, _| !id.is_empty() && !record.id.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
    }

    /// Keep only some records. The answer is whether any had to go.
    fn keep(&mut self, keep: impl Fn(&Record, Option<u32>) -> bool) -> bool {
        let before = self.records.len();
        self.records.retain(|(record, front)| keep(record, *front));
        self.records.len() != before
    }

    /// You have seen what is finished.
    pub fn seen(&mut self) -> bool {
        self.keep(|record, _| !record.is_finished())
    }

    /// A program that is stopped by force cannot say so. Forget it when the shell that started it
    /// is in front again: the shell of the pane, for which `front` is None, or another one that
    /// runs in there. That one is older than the program, so its number is lower.
    pub fn check(&mut self, front: Option<u32>) -> bool {
        let ended = |program: u32| front.is_none_or(|front| front < program);
        self.keep(|record, program| record.is_finished() || !program.is_some_and(ended))
    }

    /// The most urgent record, if one is worth showing. Of two that are equal, the newest.
    pub fn urgent(&self) -> Option<&Record> {
        self.records.iter().map(|(record, _)| record).filter(|record| record.state > State::Idle).max_by_key(|record| record.state)
    }

    /// The name of the program behind a record. A part of its work often leaves it out.
    pub fn program(&self, record: &Record) -> Option<String> {
        let mut id = record.id.as_str();
        let app = loop {
            let app = self.records.iter().find(|(other, _)| other.id == id).and_then(|(other, _)| other.app.as_ref());
            if app.is_some() || id.is_empty() {
                break app?;
            }
            id = id.rsplit_once('/').map_or("", |(whole, _)| whole);
        };
        let capital = |word: &str| word.chars().take(1).flat_map(char::to_uppercase).chain(word.chars().skip(1)).collect::<String>();
        Some(app.split(['-', '_']).map(capital).collect::<Vec<_>>().join(" "))
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What mterm hears when a program prints this, in pieces of some size.
    fn heard(printed: &[u8], piece: usize) -> Vec<Message> {
        let (mut ear, mut messages) = (Ear::default(), Vec::new());
        printed.chunks(piece).for_each(|bytes| ear.listen(bytes, |message| messages.push(message)));
        messages
    }

    fn report(pairs: &str) -> Option<Record> {
        match heard(format!("\x1b]7501;{pairs}\x1b\\").as_bytes(), 9999).pop()? {
            Message::Report(record) => Some(record),
            other => panic!("{other:?}"),
        }
    }

    /// A pane after some reports. All of them come from program 50.
    fn after(reports: &[&str]) -> Status {
        let mut status = Status::default();
        for message in reports.iter().flat_map(|pairs| heard(format!("\x1b]7501;{pairs}\x07").as_bytes(), 9999)) {
            status.hear(message, || Some(50));
        }
        status
    }

    fn shown(status: &Status) -> String {
        status.urgent().map_or(String::new(), |record| format!("{}{}", record.id, record.word()))
    }

    #[test]
    fn finds_messages_between_other_text_and_in_pieces() {
        let printed = "a\x1b]7501;?\x07ကို\x1b[31m\x1b]7501;state=done\x1b\\\x1b]0;7501;state=idle\x07\x1b]133;A;x=1\x07\x1b]133;B\x07\x1b[!pc\x1b(c\x1bc\x1b]133;A\x1b\\";
        let done = report("state=done").unwrap();
        for piece in 1..printed.len() {
            let expected = [Message::Question, Message::Report(done.clone()), Message::Prompt, Message::Reset, Message::Prompt];
            assert_eq!(heard(printed.as_bytes(), piece), expected, "in pieces of {piece}");
        }
    }

    #[test]
    fn hears_only_whole_messages() {
        let whole = "\x1b]7501;state=done\x07";
        for broken in ["\x1b]7501;state=done", "\x1b]7501;state=done\x1b[0m", "\x1b]7501;state=done\x18\x07", "\x1b]7501;state=done\x1b]0;title\x07", "7501;state=done\x07", "\x1b[7501;state=done\x07"] {
            assert_eq!(heard(broken.as_bytes(), 9), [], "{broken:?}");
            assert!(!heard(format!("{broken}\x1b\\{whole}").as_bytes(), 9).is_empty(), "{broken:?} does not spoil the next one");
        }
        let mut ear = Ear::default();
        (0..1000).for_each(|_| ear.listen(&[b'x'; 1000], |_| ()));
        ear.listen(b"\x1b]7501;", |_| ());
        (0..1000).for_each(|_| ear.listen(&[b'x'; 1000], |_| ()));
        assert!(ear.heard.len() <= LONGEST, "a message without an end takes no more memory");
    }

    #[test]
    fn reads_what_claude_code_sends() {
        let record = report("state=blocked:app=claude-code:kind=permission:msg=YXBwcm92ZSBCYXNoOiBweXRob24zIC1jICJwcmludCg2ICogNykiID4gbWFkZS1ieS10ZXN0").unwrap();
        assert_eq!((record.word().as_str(), record.sentence()), ("waiting", "is waiting for your approval"));
        assert_eq!(record.details().as_deref(), Some("approve Bash: python3 -c \"print(6 * 7)\" > made-by-test"));
        let record = report("state=blocked:app=claude-code:kind=question:msg=YW5zd2VyOiBXaGljaCBjb2xvdXI/IChSZWQgwrcgQmx1ZSk=").unwrap();
        assert_eq!((record.sentence(), record.details().as_deref()), ("is waiting for your answer", Some("answer: Which colour? (Red · Blue)")));
        let status = after(&["state=done:app=claude-code"]);
        assert_eq!(status.program(status.urgent().unwrap()).as_deref(), Some("Claude Code"));
    }

    #[test]
    fn reads_the_parts_of_a_job() {
        let status = after(&["state=working:app=deploy", "state=working:id=eu:progress=40", "state=blocked:kind=permission:id=eu/west:title=RVUgV2VzdA==:msg=UHVzaD8="]);
        let record = status.urgent().unwrap();
        assert_eq!((status.program(record).as_deref(), record.details().as_deref()), (Some("Deploy"), Some("EU West: Push?")));
        assert_eq!(report("state=working:id=a/b:progress=40").unwrap().word(), "working 40%");
        assert_eq!(report("state=working:id=a/b").unwrap().details().as_deref(), Some("b"));
        assert_eq!(report("state=working").unwrap().details(), None);
        let status = after(&["state=done:id=a:app=x"]);
        assert_eq!(status.program(&report("state=done:id=ab").unwrap()), None, "a is not a part of ab");
    }

    #[test]
    fn skips_bad_parts_of_a_report() {
        let plain = report("state=idle").unwrap();
        for pairs in ["state=working:state=idle", " state = idle ", "state=idle:new=x", "x:=y:state=idle", "state=idle:kind=a b", "state=idle:msg=é", "state=idle;x:state=idle"] {
            assert_eq!(report(pairs).as_ref(), Some(&plain), "{pairs}");
        }
        for pairs in ["app=a/b", "msg=", "kind=permission", "progress=5"] {
            assert_eq!(report(&format!("state=idle:{pairs}")).as_ref(), Some(&plain), "{pairs}");
        }
        for pairs in ["progress=101", "progress=-1", "progress=+5", "progress=x", "progress=", "progress=999", "kind=permission"] {
            assert_eq!(report(&format!("state=working:{pairs}")), report("state=working"), "{pairs}");
        }
        assert_eq!(report("state=blocked:kind=new"), report("state=blocked"));
    }

    #[test]
    fn refuses_bad_reports() {
        let long = |key: &str, count: usize| format!("state=idle:{key}={}", "a".repeat(count));
        let mut bad: Vec<String> = ["app=x", "state=", "state=new", "?x", ""].map(str::to_owned).into();
        bad.extend(["id=", "id=a//b", "id=/a", "id=a,b", "id=1/2/3/4/5/6/7/8/9"].map(|id| format!("state=idle:{id}")));
        bad.extend(["msg=a", "msg=/w==", "title=G1s=", "msg=YQpi", "msg=wpo="].map(|text| format!("state=idle:{text}")));
        bad.extend([long("id", 33), long("app", 33), long("title", 260), long("msg", 2736), long("other", 4096), format!("state=idle:{}=x", "k".repeat(17))]);
        for pairs in bad {
            assert_eq!(report(&pairs), None, "{pairs}");
        }
        for longest in [format!("msg={}", "YWFh".repeat(682)), format!("title={}", "YWFh".repeat(64)), format!("app={}", "a".repeat(32)), "id=1/2/3/4/5/6/7/8".to_owned()] {
            assert!(report(&format!("state=idle:{longest}")).is_some(), "{longest}");
        }
    }

    #[test]
    fn messages_hide_nothing() {
        assert_eq!(visible("safe\u{202e}txt.exe\u{200b}\u{feff}\u{2066}\u{e0041}\n"), "safetxt.exe");
        assert_eq!(visible("မင်္ဂလာပါ 👨\u{200d}👩 \u{200c}!"), "မင်္ဂလာပါ 👨\u{200d}👩 \u{200c}!");
        assert_eq!(report("state=idle:msg=4oCu").unwrap().message, None, "nothing but an invisible character");
    }

    #[test]
    fn shows_the_most_urgent_and_then_the_newest() {
        assert_eq!(shown(&after(&["state=idle"])), "", "idle is not worth showing");
        assert_eq!(shown(&after(&["state=working", "state=blocked:id=b", "state=done", "state=error:id=c"])), "bwaiting");
        assert_eq!(shown(&after(&["state=blocked:id=b", "state=blocked:id=c", "state=working"])), "cwaiting");
        assert_eq!(shown(&after(&["state=blocked:id=b", "state=blocked:id=c", "state=blocked:id=b"])), "bwaiting");
        assert_eq!(shown(&after(&["state=blocked", "state=working"])), "working", "a report takes the place of the last one");
    }

    #[test]
    fn knows_what_is_news() {
        let mut status = Status::default();
        let mut news = |pairs: &str| {
            status.report(report(pairs).unwrap(), None);
            status.news.take().is_some()
        };
        assert!(!news("state=working") && news("state=done") && !news("state=done"), "saying it again is no news");
        assert!(news("state=blocked:msg=YQ==") && news("state=blocked:msg=Yg=="), "another question is");
        assert!(!news("state=idle") && news("state=blocked:msg=Yg=="));
        assert!(news("state=done:id=a") && news("state=done:id=b") && !news("state=done:id=a"));
    }

    #[test]
    fn tells_the_main_loop_only_once() {
        let mut status = Status::default();
        let mut tell = |pairs: &str| status.hear(Message::Report(report(pairs).unwrap()), || None);
        assert!(tell("state=working") && !tell("state=done"), "it has not looked yet");
        status.changed = false;
        assert!(!status.hear(Message::Question, || None) && !status.hear(Message::Clear("x".into()), || None));
        assert!(!status.hear(Message::Report(report("state=done").unwrap()), || None), "nothing changed");
        assert!(status.hear(Message::Reset, || None) && status.is_empty());
    }

    #[test]
    fn clearing_takes_the_parts_along() {
        let reports = ["state=working", "state=done:id=a", "state=error:id=a/b", "state=blocked:id=ab"];
        let clear = |pairs: &str| after(&[&reports[..], &[pairs]].concat());
        assert_eq!(shown(&clear("state=clear:id=ab")), "a/berror");
        assert_eq!(shown(&clear("state=clear:id=a")), "abwaiting");
        assert_eq!(clear("state=clear:id=a").records.len(), 2);
        assert!(clear("state=clear").is_empty());
    }

    #[test]
    fn what_is_finished_stays_until_you_have_seen_it() {
        let reports = ["state=done", "state=working:id=a", "state=blocked:id=b", "state=idle:id=c"];
        let mut status = after(&reports);
        status.hear(Message::Prompt, || None);
        assert_eq!((shown(&status).as_str(), status.records.len()), ("done", 1));
        assert!(status.seen() && status.is_empty());
        let mut status = after(&reports);
        status.seen();
        assert_eq!(shown(&status), "bwaiting", "seeing it is not an answer");
    }

    #[test]
    fn forgets_programs_that_were_stopped() {
        let left = |program: Option<u32>, front: Option<u32>| {
            let mut status = Status::default();
            status.report(report("state=working").unwrap(), program);
            !status.check(front)
        };
        assert!(left(Some(50), Some(50)), "it is still in front");
        assert!(!left(Some(50), None), "the shell is back");
        assert!(!left(Some(50), Some(40)), "a shell inside the shell is back");
        assert!(left(Some(50), Some(60)), "the next command of the same line runs now");
        assert!(left(None, Some(60)) && left(None, None), "the shell itself said so");
        let mut status = after(&["state=done", "state=error:id=a"]);
        assert!(!status.check(None), "what is finished stays");
    }

    #[test]
    fn keeps_only_so_many_records() {
        let mut status = after(&["state=blocked"]);
        for i in 0..200 {
            status.report(report(&format!("state=working:id=job{i}")).unwrap(), None);
        }
        assert_eq!(status.records.len(), MOST_RECORDS);
        assert_eq!(shown(&status), "job199working");
    }
}
