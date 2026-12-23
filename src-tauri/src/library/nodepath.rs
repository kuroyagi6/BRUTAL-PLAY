//! Node's `path` functions that shape the strings the renderer stores:
//! `path.join` (win32 flavour on Windows, so child paths come out exactly as
//! Electron built them) and `path.extname`.

#[cfg(windows)]
fn is_sep(c: char) -> bool {
    c == '\\' || c == '/'
}
#[cfg(not(windows))]
fn is_sep(c: char) -> bool {
    c == '/'
}
#[cfg(windows)]
const SEP: char = '\\';
#[cfg(not(windows))]
const SEP: char = '/';

/// Node's internal normalizeString (works on chars; every special char is ASCII).
fn normalize_string(path: &[char], allow_above_root: bool) -> String {
    let mut res: Vec<char> = Vec::new();
    let mut last_segment_length: usize = 0;
    let mut last_slash: isize = -1;
    let mut dots: i32 = 0;
    let mut code = '\0';
    let n = path.len();
    let mut i = 0usize;
    while i <= n {
        if i < n {
            code = path[i];
        } else if is_sep(code) {
            break;
        } else {
            code = '/';
        }
        if is_sep(code) {
            if last_slash == i as isize - 1 || dots == 1 {
                // NOOP
            } else if dots == 2 {
                let ends_dotdot = res.len() >= 2 && res[res.len() - 1] == '.' && res[res.len() - 2] == '.';
                if res.len() < 2 || last_segment_length != 2 || !ends_dotdot {
                    if res.len() > 2 {
                        match res.iter().rposition(|&c| c == SEP) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(idx) => {
                                res.truncate(idx);
                                let last = res.iter().rposition(|&c| c == SEP).map(|p| p as isize).unwrap_or(-1);
                                last_segment_length = (res.len() as isize - 1 - last) as usize;
                            }
                        }
                        last_slash = i as isize;
                        dots = 0;
                        i += 1;
                        continue;
                    } else if !res.is_empty() {
                        res.clear();
                        last_segment_length = 0;
                        last_slash = i as isize;
                        dots = 0;
                        i += 1;
                        continue;
                    }
                }
                if allow_above_root {
                    if !res.is_empty() {
                        res.push(SEP);
                    }
                    res.extend(['.', '.']);
                    last_segment_length = 2;
                }
            } else {
                let seg = &path[(last_slash + 1) as usize..i];
                if !res.is_empty() {
                    res.push(SEP);
                }
                res.extend_from_slice(seg);
                last_segment_length = (i as isize - last_slash - 1) as usize;
            }
            last_slash = i as isize;
            dots = 0;
        } else if code == '.' && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res.into_iter().collect()
}

#[cfg(windows)]
fn is_device_root(c: char) -> bool {
    c.is_ascii_alphabetic()
}

/// path.win32.normalize
#[cfg(windows)]
pub fn normalize(path: &str) -> String {
    let p: Vec<char> = path.chars().collect();
    let len = p.len();
    if len == 0 {
        return ".".into();
    }
    let mut root_end = 0usize;
    let mut device: Option<String> = None;
    let mut is_absolute = false;
    let code = p[0];
    if len == 1 {
        return if code == '/' { "\\".into() } else { path.to_string() };
    }
    if is_sep(code) {
        is_absolute = true;
        if is_sep(p[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_sep(p[j]) {
                j += 1;
            }
            if j < len && j != last {
                let first: String = p[last..j].iter().collect();
                last = j;
                while j < len && is_sep(p[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_sep(p[j]) {
                        j += 1;
                    }
                    if j == len {
                        let rest: String = p[last..].iter().collect();
                        return format!("\\\\{first}\\{rest}\\");
                    }
                    if j != last {
                        let share: String = p[last..j].iter().collect();
                        device = Some(format!("\\\\{first}\\{share}"));
                        root_end = j;
                    }
                }
            }
        } else {
            root_end = 1;
        }
    } else if is_device_root(code) && p[1] == ':' {
        device = Some(p[..2].iter().collect());
        root_end = 2;
        if len > 2 && is_sep(p[2]) {
            is_absolute = true;
            root_end = 3;
        }
    }
    let mut tail = if root_end < len { normalize_string(&p[root_end..], !is_absolute) } else { String::new() };
    if tail.is_empty() && !is_absolute {
        tail = ".".into();
    }
    if !tail.is_empty() && is_sep(p[len - 1]) {
        tail.push('\\');
    }
    match device {
        None => {
            if is_absolute {
                format!("\\{tail}")
            } else {
                tail
            }
        }
        Some(d) => {
            if is_absolute {
                format!("{d}\\{tail}")
            } else {
                format!("{d}{tail}")
            }
        }
    }
}

/// path.posix.normalize
#[cfg(not(windows))]
pub fn normalize(path: &str) -> String {
    if path.is_empty() {
        return ".".into();
    }
    let p: Vec<char> = path.chars().collect();
    let is_absolute = p[0] == '/';
    let trailing = p[p.len() - 1] == '/';
    let mut s = normalize_string(&p, !is_absolute);
    if s.is_empty() {
        if is_absolute {
            return "/".into();
        }
        return if trailing { "./".into() } else { ".".into() };
    }
    if trailing {
        s.push('/');
    }
    if is_absolute {
        format!("/{s}")
    } else {
        s
    }
}

/// path.join(a, b) for the platform, as collectFiles calls it.
pub fn join(a: &str, b: &str) -> String {
    let parts: Vec<&str> = [a, b].into_iter().filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        return ".".into();
    }
    let mut joined = parts.join(&SEP.to_string());
    #[cfg(windows)]
    {
        let first: Vec<char> = parts[0].chars().collect();
        let mut needs_replace = true;
        let mut slash_count = 0usize;
        if is_sep(first[0]) {
            slash_count += 1;
            if first.len() > 1 && is_sep(first[1]) {
                slash_count += 1;
                if first.len() > 2 {
                    if is_sep(first[2]) {
                        slash_count += 1;
                    } else {
                        needs_replace = false;
                    }
                }
            }
        }
        if needs_replace {
            let jc: Vec<char> = joined.chars().collect();
            while slash_count < jc.len() && is_sep(jc[slash_count]) {
                slash_count += 1;
            }
            if slash_count >= 2 {
                joined = format!("\\{}", jc[slash_count..].iter().collect::<String>());
            }
        }
    }
    normalize(&joined)
}

/// path.extname (win32 flavour on Windows: a leading "C:" is skipped).
pub fn extname(path: &str) -> String {
    let p: Vec<char> = path.chars().collect();
    let mut start = 0usize;
    let mut start_dot: isize = -1;
    let mut start_part = 0usize;
    let mut end: isize = -1;
    let mut matched_slash = true;
    let mut pre_dot_state = 0i32;
    #[cfg(windows)]
    if p.len() >= 2 && p[1] == ':' && is_device_root(p[0]) {
        start = 2;
        start_part = 2;
    }
    let mut i = p.len() as isize - 1;
    while i >= start as isize {
        let c = p[i as usize];
        if is_sep(c) {
            if !matched_slash {
                start_part = i as usize + 1;
                break;
            }
            i -= 1;
            continue;
        }
        if end == -1 {
            matched_slash = false;
            end = i + 1;
        }
        if c == '.' {
            if start_dot == -1 {
                start_dot = i;
            } else if pre_dot_state != 1 {
                pre_dot_state = 1;
            }
        } else if start_dot != -1 {
            pre_dot_state = -1;
        }
        i -= 1;
    }
    if start_dot == -1
        || end == -1
        || pre_dot_state == 0
        || (pre_dot_state == 1 && start_dot == end - 1 && start_dot == start_part as isize + 1)
    {
        return String::new();
    }
    p[start_dot as usize..end as usize].iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extname_matches_node() {
        assert_eq!(extname("song.MP3"), ".MP3");
        assert_eq!(extname(".mp3"), "");
        assert_eq!(extname("a.b.flac"), ".flac");
        assert_eq!(extname("noext"), "");
        assert_eq!(extname("trailing."), ".");
        assert_eq!(extname("..mp3"), ".mp3");
    }

    #[cfg(windows)]
    #[test]
    fn win32_join_matches_node() {
        assert_eq!(join("C:\\Music", "a.mp3"), "C:\\Music\\a.mp3");
        assert_eq!(join("C:\\Music\\", "a.mp3"), "C:\\Music\\a.mp3");
        assert_eq!(join("C:/Users/x/Music/", "a.mp3"), "C:\\Users\\x\\Music\\a.mp3");
        assert_eq!(join("C:\\", "a.mp3"), "C:\\a.mp3");
        assert_eq!(join("\\\\server\\share", "a.mp3"), "\\\\server\\share\\a.mp3");
        assert_eq!(join("\\\\server\\share\\", "x"), "\\\\server\\share\\x");
        assert_eq!(join("C:\\a\\.\\b\\..", "c"), "C:\\a\\c");
        assert_eq!(join("music", "x.mp3"), "music\\x.mp3");
        assert_eq!(normalize("\\\\server\\share"), "\\\\server\\share\\");
        assert_eq!(normalize("C:"), "C:.");
    }
}
