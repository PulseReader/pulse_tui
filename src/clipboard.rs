use std::{
    env,
    io::{self, Write},
    process::{Command, Stdio},
};

const MOST_FOR_TERMINAL: usize = 75_000;

pub fn copy(text: &str) -> Result<&'static str, String> {
    let set = |name: &str| env::var_os(name).is_some_and(|value| !value.is_empty());
    if set("TMUX") && pipe("tmux", &["load-buffer", "-w", "-"], text) {
        return Ok("");
    }
    if !set("SSH_CONNECTION") && !set("SSH_TTY") {
        if cfg!(target_os = "macos") && pipe("pbcopy", &[], text) {
            return Ok("");
        }
        if set("WAYLAND_DISPLAY") && pipe("wl-copy", &[], text) {
            return Ok("");
        }
        if set("DISPLAY")
            && (pipe("xclip", &["-selection", "clipboard"], text)
                || pipe("xsel", &["--clipboard", "--input"], text))
        {
            return Ok("");
        }
    }
    if text.len() > MOST_FOR_TERMINAL {
        return Err("That’s too much to copy through the terminal. Select fewer lines.".into());
    }
    let mut out = io::stdout().lock();
    write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))
        .and_then(|()| out.flush())
        .map_err(|error| format!("The terminal didn’t take the copy: {error}."))?;
    Ok(" through the terminal")
}

fn pipe(program: &str, args: &[&str], text: &str) -> bool {
    let started = Command::new(program)
        .args(args)
        .env("LC_CTYPE", "UTF-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = started else {
        return false;
    };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut held = [0; 3];
        held[..chunk.len()].copy_from_slice(chunk);
        let joined = u32::from_be_bytes([0, held[0], held[1], held[2]]);
        for part in 0..4 {
            if part <= chunk.len() {
                out.push(SET[(joined >> (18 - 6 * part)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_every_tail_length() {
        for (text, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("ü\n", "w7wK"),
        ] {
            assert_eq!(base64(text.as_bytes()), expected, "{text:?}");
        }
    }
}
