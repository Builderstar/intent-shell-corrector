//! Static knowledge about common commands: subcommands, flags, and what kind
//! of argument they take. Dynamic providers pull live values off the system
//! (docker containers, git branches, systemd units...) with caching+timeouts.

use crate::corpus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// No known argument vocabulary: never auto-correct these args.
    None,
    /// Argument is an existing file or directory.
    Files,
    /// Argument is an existing directory.
    Dirs,
    /// Argument is a path being *created*: never auto-correct.
    NewPath,
    /// Fixed vocabulary.
    Static(&'static [&'static str]),
    /// Complete/correct against installed commands (man, which...).
    Commands,
    GitBranches,
    GitRemotes,
    DockerContainers,
    DockerImages,
    SshHosts,
    SystemdUnits,
    MakeTargets,
}

#[derive(Debug)]
pub struct Sub {
    pub name: &'static str,
    pub flags: &'static [&'static str],
    pub arg: Provider,
}

#[derive(Debug)]
pub struct Spec {
    pub name: &'static str,
    pub flags: &'static [&'static str],
    pub subs: &'static [Sub],
    pub arg: Provider,
}

/// Commands that wrap another command: skip them when finding the "real"
/// command of a segment (`sudo docker ...` -> docker).
pub const WRAPPERS: &[&str] = &[
    "sudo", "doas", "env", "nohup", "nice", "time", "command", "builtin", "exec", "watch", "xargs",
    "strace", "ltrace", "timeout",
];

#[allow(dead_code)] // kept as the API for the static tables; engine uses USpec
pub fn find(cmd: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.name == cmd)
}

/// Resolve a provider to concrete values. Files/Dirs are handled by the
/// engine directly (they need the partial path) and return empty here.
pub fn provider_values(p: Provider) -> Vec<String> {
    match p {
        Provider::None | Provider::Files | Provider::Dirs | Provider::NewPath => Vec::new(),
        Provider::Static(list) => list.iter().map(|s| s.to_string()).collect(),
        Provider::Commands => corpus::commands(),
        Provider::GitBranches => {
            let cwd = std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let key = format!("git_branches_{:x}", corpus::hash_str(&cwd));
            corpus::provider_cmd(
                &key,
                &[
                    "git",
                    "for-each-ref",
                    "--format=%(refname:short)",
                    "refs/heads",
                    "refs/remotes",
                ],
                15,
                400,
            )
        }
        Provider::GitRemotes => {
            let cwd = std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let key = format!("git_remotes_{:x}", corpus::hash_str(&cwd));
            corpus::provider_cmd(&key, &["git", "remote"], 60, 400)
        }
        Provider::DockerContainers => corpus::provider_cmd(
            "docker_containers",
            &["docker", "ps", "-a", "--format", "{{.Names}}"],
            10,
            700,
        ),
        Provider::DockerImages => corpus::provider_cmd(
            "docker_images",
            &["docker", "images", "--format", "{{.Repository}}:{{.Tag}}"],
            30,
            700,
        )
        .into_iter()
        .filter(|l| !l.contains("<none>"))
        .collect(),
        Provider::SshHosts => corpus::ssh_hosts(),
        Provider::SystemdUnits => corpus::provider_cmd(
            "systemd_units",
            &[
                "systemctl",
                "list-unit-files",
                "--no-legend",
                "--plain",
                "--no-pager",
            ],
            120,
            900,
        )
        .into_iter()
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect(),
        Provider::MakeTargets => corpus::make_targets(),
    }
}

// ---------------------------------------------------------------- git

static GIT_SUBS: &[Sub] = &[
    Sub {
        name: "status",
        flags: &["-s", "--short", "-b"],
        arg: Provider::None,
    },
    Sub {
        name: "add",
        flags: &["-A", "-p", "-u", "--all"],
        arg: Provider::Files,
    },
    Sub {
        name: "commit",
        flags: &["-m", "-a", "-am", "--amend", "--no-verify", "-s", "--fixup"],
        arg: Provider::Files,
    },
    Sub {
        name: "push",
        flags: &[
            "-u",
            "--force",
            "--force-with-lease",
            "--tags",
            "--delete",
            "--set-upstream",
        ],
        arg: Provider::GitRemotes,
    },
    Sub {
        name: "pull",
        flags: &["--rebase", "--ff-only", "--autostash"],
        arg: Provider::GitRemotes,
    },
    Sub {
        name: "fetch",
        flags: &["--all", "--prune"],
        arg: Provider::GitRemotes,
    },
    Sub {
        name: "checkout",
        flags: &["-b", "-B", "--track", "-f"],
        arg: Provider::GitBranches,
    },
    Sub {
        name: "switch",
        flags: &["-c", "-C", "--detach"],
        arg: Provider::GitBranches,
    },
    Sub {
        name: "branch",
        flags: &["-d", "-D", "-m", "-a", "-r", "--list", "--show-current"],
        arg: Provider::GitBranches,
    },
    Sub {
        name: "merge",
        flags: &["--no-ff", "--squash", "--abort", "--continue"],
        arg: Provider::GitBranches,
    },
    Sub {
        name: "rebase",
        flags: &["-i", "--continue", "--abort", "--onto"],
        arg: Provider::GitBranches,
    },
    Sub {
        name: "log",
        flags: &["--oneline", "--graph", "--all", "-p", "--stat"],
        arg: Provider::None,
    },
    Sub {
        name: "diff",
        flags: &["--staged", "--cached", "--stat", "--name-only"],
        arg: Provider::Files,
    },
    Sub {
        name: "stash",
        flags: &[],
        arg: Provider::Static(&["push", "pop", "apply", "drop", "list", "show", "clear"]),
    },
    Sub {
        name: "restore",
        flags: &["--staged", "--source"],
        arg: Provider::Files,
    },
    Sub {
        name: "reset",
        flags: &["--hard", "--soft", "--mixed"],
        arg: Provider::Files,
    },
    Sub {
        name: "rm",
        flags: &["-r", "--cached", "-f"],
        arg: Provider::Files,
    },
    Sub {
        name: "mv",
        flags: &[],
        arg: Provider::Files,
    },
    Sub {
        name: "clone",
        flags: &["--depth", "--recursive", "-b"],
        arg: Provider::None,
    },
    Sub {
        name: "init",
        flags: &["--bare"],
        arg: Provider::None,
    },
    Sub {
        name: "remote",
        flags: &["-v"],
        arg: Provider::Static(&["add", "remove", "rename", "set-url", "show", "prune"]),
    },
    Sub {
        name: "tag",
        flags: &["-a", "-d", "-l", "-m"],
        arg: Provider::None,
    },
    Sub {
        name: "show",
        flags: &["--stat"],
        arg: Provider::None,
    },
    Sub {
        name: "blame",
        flags: &["-L"],
        arg: Provider::Files,
    },
    Sub {
        name: "cherry-pick",
        flags: &["--continue", "--abort", "-n"],
        arg: Provider::None,
    },
    Sub {
        name: "revert",
        flags: &["--no-commit"],
        arg: Provider::None,
    },
    Sub {
        name: "worktree",
        flags: &[],
        arg: Provider::Static(&["add", "list", "remove", "prune"]),
    },
    Sub {
        name: "bisect",
        flags: &[],
        arg: Provider::Static(&["start", "good", "bad", "reset", "skip"]),
    },
    Sub {
        name: "grep",
        flags: &["-n", "-i"],
        arg: Provider::None,
    },
    Sub {
        name: "clean",
        flags: &["-fd", "-n", "-x"],
        arg: Provider::None,
    },
    Sub {
        name: "config",
        flags: &["--global", "--list", "--unset"],
        arg: Provider::None,
    },
    Sub {
        name: "submodule",
        flags: &[],
        arg: Provider::Static(&["update", "init", "add", "status", "foreach"]),
    },
    Sub {
        name: "reflog",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "apply",
        flags: &["--check"],
        arg: Provider::Files,
    },
    Sub {
        name: "shortlog",
        flags: &["-sn"],
        arg: Provider::None,
    },
    Sub {
        name: "describe",
        flags: &["--tags"],
        arg: Provider::None,
    },
];

// ---------------------------------------------------------------- docker

static DOCKER_EXEC_FLAGS: &[&str] = &[
    "-it",
    "-i",
    "-t",
    "-d",
    "-e",
    "-u",
    "-w",
    "--env",
    "--user",
    "--workdir",
    "--privileged",
];

static DOCKER_SUBS: &[Sub] = &[
    Sub {
        name: "run",
        flags: &[
            "-it",
            "-d",
            "--rm",
            "-p",
            "-v",
            "-e",
            "--name",
            "--network",
            "--entrypoint",
        ],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "exec",
        flags: DOCKER_EXEC_FLAGS,
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "ps",
        flags: &["-a", "-q", "--format"],
        arg: Provider::None,
    },
    Sub {
        name: "images",
        flags: &["-a", "-q"],
        arg: Provider::None,
    },
    Sub {
        name: "pull",
        flags: &[],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "push",
        flags: &[],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "build",
        flags: &["-t", "-f", "--no-cache"],
        arg: Provider::Dirs,
    },
    Sub {
        name: "stop",
        flags: &["-t"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "start",
        flags: &["-a", "-i"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "restart",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "rm",
        flags: &["-f", "-v"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "rmi",
        flags: &["-f"],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "kill",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "logs",
        flags: &["-f", "--tail", "--since"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "inspect",
        flags: &["--format"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "attach",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "top",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "stats",
        flags: &["--no-stream"],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "pause",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "unpause",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "port",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "rename",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "cp",
        flags: &[],
        arg: Provider::Files,
    },
    Sub {
        name: "commit",
        flags: &[],
        arg: Provider::DockerContainers,
    },
    Sub {
        name: "tag",
        flags: &[],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "save",
        flags: &["-o"],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "load",
        flags: &["-i"],
        arg: Provider::Files,
    },
    Sub {
        name: "history",
        flags: &[],
        arg: Provider::DockerImages,
    },
    Sub {
        name: "network",
        flags: &[],
        arg: Provider::Static(&[
            "ls",
            "create",
            "rm",
            "inspect",
            "connect",
            "disconnect",
            "prune",
        ]),
    },
    Sub {
        name: "volume",
        flags: &[],
        arg: Provider::Static(&["ls", "create", "rm", "inspect", "prune"]),
    },
    Sub {
        name: "system",
        flags: &[],
        arg: Provider::Static(&["prune", "df", "info", "events"]),
    },
    Sub {
        name: "compose",
        flags: &["-f", "-d"],
        arg: Provider::Static(&[
            "up", "down", "ps", "logs", "build", "pull", "restart", "exec", "run", "stop", "start",
            "config",
        ]),
    },
    Sub {
        name: "info",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "version",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "login",
        flags: &["-u"],
        arg: Provider::None,
    },
    Sub {
        name: "logout",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "search",
        flags: &[],
        arg: Provider::None,
    },
];

// ---------------------------------------------------------------- systemctl

static SYSTEMCTL_SUBS: &[Sub] = &[
    Sub {
        name: "start",
        flags: &["--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "stop",
        flags: &["--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "restart",
        flags: &["--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "reload",
        flags: &["--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "status",
        flags: &["--user", "-n"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "enable",
        flags: &["--now", "--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "disable",
        flags: &["--now", "--user"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "mask",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "unmask",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "is-active",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "is-enabled",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "is-failed",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "cat",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "edit",
        flags: &["--full"],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "show",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "reset-failed",
        flags: &[],
        arg: Provider::SystemdUnits,
    },
    Sub {
        name: "daemon-reload",
        flags: &["--user"],
        arg: Provider::None,
    },
    Sub {
        name: "daemon-reexec",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "list-units",
        flags: &["--failed", "--all"],
        arg: Provider::None,
    },
    Sub {
        name: "list-unit-files",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "list-timers",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "reboot",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "poweroff",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "suspend",
        flags: &[],
        arg: Provider::None,
    },
];

// ---------------------------------------------------------------- kubectl

static K8S_KINDS: &[&str] = &[
    "pods",
    "pod",
    "deployments",
    "deployment",
    "services",
    "service",
    "nodes",
    "namespaces",
    "configmaps",
    "secrets",
    "ingress",
    "jobs",
    "cronjobs",
    "pv",
    "pvc",
    "events",
    "replicasets",
    "statefulsets",
    "daemonsets",
    "endpoints",
];

static KUBECTL_SUBS: &[Sub] = &[
    Sub {
        name: "get",
        flags: &["-n", "-A", "-o", "--all-namespaces", "-w"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "describe",
        flags: &["-n"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "delete",
        flags: &["-n", "-f", "--all"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "edit",
        flags: &["-n"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "explain",
        flags: &[],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "apply",
        flags: &["-f", "-k", "-n"],
        arg: Provider::Files,
    },
    Sub {
        name: "create",
        flags: &["-f", "-n"],
        arg: Provider::None,
    },
    Sub {
        name: "logs",
        flags: &["-f", "-n", "--tail", "-c"],
        arg: Provider::None,
    },
    Sub {
        name: "exec",
        flags: &["-it", "-n", "--"],
        arg: Provider::None,
    },
    Sub {
        name: "port-forward",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "scale",
        flags: &["--replicas", "-n"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "rollout",
        flags: &["-n"],
        arg: Provider::Static(&["status", "restart", "undo", "history"]),
    },
    Sub {
        name: "config",
        flags: &[],
        arg: Provider::Static(&[
            "view",
            "use-context",
            "get-contexts",
            "set-context",
            "current-context",
        ]),
    },
    Sub {
        name: "top",
        flags: &["-n"],
        arg: Provider::Static(&["pods", "nodes"]),
    },
    Sub {
        name: "label",
        flags: &["-n"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "annotate",
        flags: &["-n"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "patch",
        flags: &["-n", "-p"],
        arg: Provider::Static(K8S_KINDS),
    },
    Sub {
        name: "cp",
        flags: &["-n"],
        arg: Provider::Files,
    },
    Sub {
        name: "version",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "cluster-info",
        flags: &[],
        arg: Provider::None,
    },
];

// ---------------------------------------------------------------- misc

static CARGO_SUBS: &[Sub] = &[
    Sub {
        name: "build",
        flags: &["--release", "--all-features"],
        arg: Provider::None,
    },
    Sub {
        name: "run",
        flags: &["--release", "--bin", "--example"],
        arg: Provider::None,
    },
    Sub {
        name: "test",
        flags: &["--release", "--", "--nocapture"],
        arg: Provider::None,
    },
    Sub {
        name: "check",
        flags: &["--all-targets"],
        arg: Provider::None,
    },
    Sub {
        name: "clippy",
        flags: &["--fix", "--all-targets"],
        arg: Provider::None,
    },
    Sub {
        name: "fmt",
        flags: &["--check"],
        arg: Provider::None,
    },
    Sub {
        name: "add",
        flags: &["--dev", "--features"],
        arg: Provider::None,
    },
    Sub {
        name: "remove",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "new",
        flags: &["--lib"],
        arg: Provider::NewPath,
    },
    Sub {
        name: "init",
        flags: &["--lib"],
        arg: Provider::None,
    },
    Sub {
        name: "doc",
        flags: &["--open"],
        arg: Provider::None,
    },
    Sub {
        name: "bench",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "update",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "clean",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "publish",
        flags: &["--dry-run"],
        arg: Provider::None,
    },
    Sub {
        name: "install",
        flags: &["--path", "--locked"],
        arg: Provider::None,
    },
    Sub {
        name: "tree",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "search",
        flags: &[],
        arg: Provider::None,
    },
];

static NPM_SUBS: &[Sub] = &[
    Sub {
        name: "install",
        flags: &["-D", "--save-dev", "-g", "--global"],
        arg: Provider::None,
    },
    Sub {
        name: "uninstall",
        flags: &["-g"],
        arg: Provider::None,
    },
    Sub {
        name: "run",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "test",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "start",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "build",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "ci",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "init",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "publish",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "exec",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "create",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "link",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "audit",
        flags: &["fix"],
        arg: Provider::None,
    },
    Sub {
        name: "outdated",
        flags: &[],
        arg: Provider::None,
    },
];

static APT_SUBS: &[Sub] = &[
    Sub {
        name: "install",
        flags: &["-y", "--no-install-recommends"],
        arg: Provider::None,
    },
    Sub {
        name: "remove",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "purge",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "update",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "upgrade",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "full-upgrade",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "search",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "show",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "list",
        flags: &["--installed", "--upgradable"],
        arg: Provider::None,
    },
    Sub {
        name: "autoremove",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "clean",
        flags: &[],
        arg: Provider::None,
    },
];

static TMUX_SUBS: &[Sub] = &[
    Sub {
        name: "new-session",
        flags: &["-s", "-d"],
        arg: Provider::None,
    },
    Sub {
        name: "new",
        flags: &["-s", "-d"],
        arg: Provider::None,
    },
    Sub {
        name: "attach",
        flags: &["-t"],
        arg: Provider::None,
    },
    Sub {
        name: "attach-session",
        flags: &["-t"],
        arg: Provider::None,
    },
    Sub {
        name: "kill-session",
        flags: &["-t"],
        arg: Provider::None,
    },
    Sub {
        name: "kill-server",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "list-sessions",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "ls",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "new-window",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "split-window",
        flags: &["-h", "-v"],
        arg: Provider::None,
    },
    Sub {
        name: "detach",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "rename-session",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "source-file",
        flags: &[],
        arg: Provider::Files,
    },
];

static IP_SUBS: &[Sub] = &[
    Sub {
        name: "addr",
        flags: &["show"],
        arg: Provider::Static(&["show", "add", "del", "flush"]),
    },
    Sub {
        name: "link",
        flags: &[],
        arg: Provider::Static(&["show", "set", "add", "delete"]),
    },
    Sub {
        name: "route",
        flags: &[],
        arg: Provider::Static(&["show", "add", "del", "get", "flush"]),
    },
    Sub {
        name: "neigh",
        flags: &[],
        arg: Provider::Static(&["show", "add", "del", "flush"]),
    },
    Sub {
        name: "rule",
        flags: &[],
        arg: Provider::Static(&["show", "add", "del"]),
    },
];

static PIP_SUBS: &[Sub] = &[
    Sub {
        name: "install",
        flags: &["-U", "--upgrade", "-r", "-e"],
        arg: Provider::None,
    },
    Sub {
        name: "uninstall",
        flags: &["-y"],
        arg: Provider::None,
    },
    Sub {
        name: "list",
        flags: &["--outdated"],
        arg: Provider::None,
    },
    Sub {
        name: "show",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "freeze",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "download",
        flags: &[],
        arg: Provider::None,
    },
];

static GO_SUBS: &[Sub] = &[
    Sub {
        name: "build",
        flags: &["-o", "-v", "-race"],
        arg: Provider::None,
    },
    Sub {
        name: "run",
        flags: &["-race"],
        arg: Provider::Files,
    },
    Sub {
        name: "test",
        flags: &["-v", "-run", "-race", "-count"],
        arg: Provider::None,
    },
    Sub {
        name: "get",
        flags: &["-u"],
        arg: Provider::None,
    },
    Sub {
        name: "install",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "mod",
        flags: &[],
        arg: Provider::Static(&[
            "tidy", "download", "init", "vendor", "why", "graph", "verify",
        ]),
    },
    Sub {
        name: "fmt",
        flags: &[],
        arg: Provider::Files,
    },
    Sub {
        name: "vet",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "generate",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "doc",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "env",
        flags: &["-w"],
        arg: Provider::None,
    },
    Sub {
        name: "clean",
        flags: &["-cache", "-modcache"],
        arg: Provider::None,
    },
    Sub {
        name: "version",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "work",
        flags: &[],
        arg: Provider::Static(&["init", "use", "sync"]),
    },
    Sub {
        name: "tool",
        flags: &[],
        arg: Provider::None,
    },
];

static TERRAFORM_SUBS: &[Sub] = &[
    Sub {
        name: "init",
        flags: &["-upgrade", "-reconfigure"],
        arg: Provider::None,
    },
    Sub {
        name: "plan",
        flags: &["-out", "-var-file", "-target"],
        arg: Provider::None,
    },
    Sub {
        name: "apply",
        flags: &["-auto-approve", "-var-file", "-target"],
        arg: Provider::None,
    },
    Sub {
        name: "destroy",
        flags: &["-auto-approve", "-target"],
        arg: Provider::None,
    },
    Sub {
        name: "validate",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "fmt",
        flags: &["-recursive", "-check"],
        arg: Provider::None,
    },
    Sub {
        name: "state",
        flags: &[],
        arg: Provider::Static(&["list", "show", "mv", "rm", "pull", "push"]),
    },
    Sub {
        name: "workspace",
        flags: &[],
        arg: Provider::Static(&["list", "select", "new", "delete", "show"]),
    },
    Sub {
        name: "output",
        flags: &["-json"],
        arg: Provider::None,
    },
    Sub {
        name: "import",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "providers",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "refresh",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "taint",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "untaint",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "show",
        flags: &["-json"],
        arg: Provider::None,
    },
    Sub {
        name: "console",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "version",
        flags: &[],
        arg: Provider::None,
    },
];

static HELM_SUBS: &[Sub] = &[
    Sub {
        name: "install",
        flags: &["-f", "-n", "--create-namespace", "--set"],
        arg: Provider::None,
    },
    Sub {
        name: "upgrade",
        flags: &["--install", "-f", "-n", "--set"],
        arg: Provider::None,
    },
    Sub {
        name: "uninstall",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "list",
        flags: &["-A", "-n"],
        arg: Provider::None,
    },
    Sub {
        name: "repo",
        flags: &[],
        arg: Provider::Static(&["add", "update", "list", "remove", "index"]),
    },
    Sub {
        name: "search",
        flags: &[],
        arg: Provider::Static(&["repo", "hub"]),
    },
    Sub {
        name: "status",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "rollback",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "history",
        flags: &["-n"],
        arg: Provider::None,
    },
    Sub {
        name: "template",
        flags: &["-f"],
        arg: Provider::None,
    },
    Sub {
        name: "pull",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "push",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "get",
        flags: &["-n"],
        arg: Provider::Static(&["values", "manifest", "notes", "all"]),
    },
    Sub {
        name: "version",
        flags: &[],
        arg: Provider::None,
    },
];

static NMCLI_SUBS: &[Sub] = &[
    Sub {
        name: "device",
        flags: &[],
        arg: Provider::Static(&["status", "show", "connect", "disconnect", "wifi", "monitor"]),
    },
    Sub {
        name: "connection",
        flags: &[],
        arg: Provider::Static(&[
            "show", "up", "down", "add", "delete", "modify", "reload", "edit",
        ]),
    },
    Sub {
        name: "general",
        flags: &[],
        arg: Provider::Static(&["status", "hostname", "permissions"]),
    },
    Sub {
        name: "radio",
        flags: &[],
        arg: Provider::Static(&["wifi", "wwan", "all"]),
    },
    Sub {
        name: "networking",
        flags: &[],
        arg: Provider::Static(&["on", "off", "connectivity"]),
    },
    Sub {
        name: "monitor",
        flags: &[],
        arg: Provider::None,
    },
];

static UFW_SUBS: &[Sub] = &[
    Sub {
        name: "allow",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "deny",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "delete",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "status",
        flags: &[],
        arg: Provider::Static(&["verbose", "numbered"]),
    },
    Sub {
        name: "enable",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "disable",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "reload",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "reset",
        flags: &[],
        arg: Provider::None,
    },
    Sub {
        name: "default",
        flags: &[],
        arg: Provider::Static(&["allow", "deny", "reject"]),
    },
    Sub {
        name: "logging",
        flags: &[],
        arg: Provider::Static(&["on", "off", "low", "medium", "high", "full"]),
    },
    Sub {
        name: "app",
        flags: &[],
        arg: Provider::Static(&["list", "info", "default", "update"]),
    },
];

pub static SPECS: &[Spec] = &[
    Spec {
        name: "git",
        flags: &["--help", "--version", "-C", "-c"],
        subs: GIT_SUBS,
        arg: Provider::Files,
    },
    Spec {
        name: "docker",
        flags: &["--help", "--version", "-H"],
        subs: DOCKER_SUBS,
        arg: Provider::Files,
    },
    Spec {
        name: "podman",
        flags: &["--help", "--version"],
        subs: DOCKER_SUBS,
        arg: Provider::Files,
    },
    Spec {
        name: "systemctl",
        flags: &["--user", "--no-pager", "--now"],
        subs: SYSTEMCTL_SUBS,
        arg: Provider::SystemdUnits,
    },
    Spec {
        name: "journalctl",
        flags: &[
            "-u", "-f", "-e", "-b", "--since", "--until", "-k", "-p", "-n",
        ],
        subs: &[],
        arg: Provider::SystemdUnits,
    },
    Spec {
        name: "kubectl",
        flags: &["-n", "--context", "--kubeconfig"],
        subs: KUBECTL_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "cargo",
        flags: &["--help", "--version"],
        subs: CARGO_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "npm",
        flags: &["--help", "--version"],
        subs: NPM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "pnpm",
        flags: &["--help", "--version"],
        subs: NPM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "yarn",
        flags: &["--help", "--version"],
        subs: NPM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "pip",
        flags: &["--help", "--version"],
        subs: PIP_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "pip3",
        flags: &["--help", "--version"],
        subs: PIP_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "apt",
        flags: &["-y"],
        subs: APT_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "apt-get",
        flags: &["-y"],
        subs: APT_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "dnf",
        flags: &["-y"],
        subs: APT_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "pacman",
        flags: &[
            "-S",
            "-Ss",
            "-Syu",
            "-Sy",
            "-R",
            "-Rns",
            "-Q",
            "-Qi",
            "-Ql",
            "-Qs",
            "-Qo",
            "-F",
            "-U",
            "-Si",
            "--noconfirm",
        ],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "brew",
        flags: &[],
        subs: &[
            Sub {
                name: "install",
                flags: &["--cask"],
                arg: Provider::None,
            },
            Sub {
                name: "uninstall",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "upgrade",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "update",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "search",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "info",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "list",
                flags: &[],
                arg: Provider::None,
            },
            Sub {
                name: "services",
                flags: &[],
                arg: Provider::Static(&["start", "stop", "restart", "list"]),
            },
        ],
        arg: Provider::None,
    },
    Spec {
        name: "ssh",
        flags: &["-p", "-i", "-L", "-R", "-N", "-v", "-A", "-J"],
        subs: &[],
        arg: Provider::SshHosts,
    },
    Spec {
        name: "scp",
        flags: &["-r", "-P", "-i"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "rsync",
        flags: &["-a", "-v", "-z", "-P", "--delete", "-r"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "cd",
        flags: &[],
        subs: &[],
        arg: Provider::Dirs,
    },
    Spec {
        name: "pushd",
        flags: &[],
        subs: &[],
        arg: Provider::Dirs,
    },
    Spec {
        name: "rmdir",
        flags: &[],
        subs: &[],
        arg: Provider::Dirs,
    },
    Spec {
        name: "mkdir",
        flags: &["-p", "-m"],
        subs: &[],
        arg: Provider::NewPath,
    },
    Spec {
        name: "touch",
        flags: &[],
        subs: &[],
        arg: Provider::NewPath,
    },
    Spec {
        name: "make",
        flags: &["-j", "-C", "-f", "-B"],
        subs: &[],
        arg: Provider::MakeTargets,
    },
    Spec {
        name: "man",
        flags: &["-k"],
        subs: &[],
        arg: Provider::Commands,
    },
    Spec {
        name: "which",
        flags: &["-a"],
        subs: &[],
        arg: Provider::Commands,
    },
    Spec {
        name: "whereis",
        flags: &[],
        subs: &[],
        arg: Provider::Commands,
    },
    Spec {
        name: "whatis",
        flags: &[],
        subs: &[],
        arg: Provider::Commands,
    },
    Spec {
        name: "type",
        flags: &[],
        subs: &[],
        arg: Provider::Commands,
    },
    Spec {
        name: "tmux",
        flags: &[],
        subs: TMUX_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "ip",
        flags: &["-br", "-4", "-6"],
        subs: IP_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "kill",
        flags: &["-9", "-15", "-HUP", "-TERM", "-KILL"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "pkill",
        flags: &["-9", "-f"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "killall",
        flags: &["-9"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "chmod",
        flags: &["-R"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "chown",
        flags: &["-R"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "tar",
        flags: &["-xzf", "-czf", "-xvf", "-cvf", "-tf", "-xf", "-C"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "curl",
        flags: &["-s", "-L", "-o", "-O", "-X", "-H", "-d", "-I", "-f", "-v"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "wget",
        flags: &["-O", "-q", "-c", "-r"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "ping",
        flags: &["-c", "-i", "-4", "-6"],
        subs: &[],
        arg: Provider::SshHosts,
    },
    // pattern-first commands: complete files but never rewrite the pattern
    Spec {
        name: "grep",
        flags: &[
            "-r",
            "-i",
            "-n",
            "-v",
            "-E",
            "-F",
            "-l",
            "--include",
            "-w",
            "-c",
        ],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "rg",
        flags: &["-i", "-n", "-l", "-t", "--hidden", "-g", "-w"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "sed",
        flags: &["-i", "-e", "-n", "-E"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "awk",
        flags: &["-F", "-v"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "find",
        flags: &["-name", "-type", "-exec", "-iname", "-maxdepth"],
        subs: &[],
        arg: Provider::Dirs,
    },
    // free-text commands: never touch their words
    Spec {
        name: "echo",
        flags: &["-n", "-e"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "printf",
        flags: &[],
        subs: &[],
        arg: Provider::None,
    },
    // v0.2 additions
    Spec {
        name: "go",
        flags: &[],
        subs: GO_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "terraform",
        flags: &["-chdir"],
        subs: TERRAFORM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "tofu",
        flags: &["-chdir"],
        subs: TERRAFORM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "helm",
        flags: &["-n", "--kubeconfig"],
        subs: HELM_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "nmcli",
        flags: &["-t", "-f", "-p"],
        subs: NMCLI_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "ufw",
        flags: &["--force"],
        subs: UFW_SUBS,
        arg: Provider::None,
    },
    Spec {
        name: "ls",
        flags: &["-l", "-la", "-a", "-h", "-t", "-r", "-R", "--color"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "rm",
        flags: &["-r", "-f", "-rf", "-i", "-v", "-d"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "cp",
        flags: &["-r", "-a", "-v", "-i", "-p", "-u"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "mv",
        flags: &["-i", "-v", "-n", "-u"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "ln",
        flags: &["-s", "-f", "-n", "-v"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "cat",
        flags: &["-n", "-A"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "head",
        flags: &["-n", "-c"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "tail",
        flags: &["-n", "-f", "-c"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "wc",
        flags: &["-l", "-w", "-c"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "du",
        flags: &["-h", "-s", "-a", "-d"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "df",
        flags: &["-h", "-T", "-i"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "mount",
        flags: &["-t", "-o", "-a", "-r"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "umount",
        flags: &["-l", "-f", "-R"],
        subs: &[],
        arg: Provider::Dirs,
    },
    Spec {
        name: "zip",
        flags: &["-r", "-9", "-q"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "unzip",
        flags: &["-l", "-d", "-o", "-q"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "ffmpeg",
        flags: &[
            "-i", "-y", "-r", "-vf", "-af", "-c:v", "-c:a", "-b:v", "-an", "-vn",
        ],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "jq",
        flags: &["-r", "-c", "-s", "-n", "-e"],
        subs: &[],
        arg: Provider::None,
    },
    Spec {
        name: "python",
        flags: &["-m", "-c", "-u", "-V", "-i"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "python3",
        flags: &["-m", "-c", "-u", "-V", "-i"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "node",
        flags: &["-e", "-v", "--inspect"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "java",
        flags: &["-jar", "-cp", "-version", "-Xmx", "-Xms"],
        subs: &[],
        arg: Provider::Files,
    },
    Spec {
        name: "ps",
        flags: &["-e", "-f", "-A", "-o", "-p"],
        subs: &[],
        arg: Provider::Static(&["aux", "auxf"]),
    },
];

// =================================================================== user specs
//
// Owned spec model: built-in specs are converted into it at engine start, and
// users can add their own via a simple declarative format in
// ~/.config/intent/specs.conf and ~/.config/intent/specs.d/*.conf:
//
//   command mycli
//     flags --verbose -v
//     arg none
//     sub deploy : flags --env ; arg static:staging,production
//     sub logs : arg cmd:mycli list-services
//

/// File-ish behavior summary of a provider (drives path completion/fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    Other,
    Files,
    Dirs,
    NewPath,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UProvider {
    /// A built-in provider.
    P(Provider),
    /// User-supplied fixed vocabulary.
    Static(Vec<String>),
    /// User-supplied provider command (stdout lines = vocabulary).
    Cmd(Vec<String>),
}

impl UProvider {
    pub fn kind(&self) -> ArgKind {
        match self {
            UProvider::P(Provider::Files) => ArgKind::Files,
            UProvider::P(Provider::Dirs) => ArgKind::Dirs,
            UProvider::P(Provider::NewPath) => ArgKind::NewPath,
            _ => ArgKind::Other,
        }
    }
}

#[derive(Debug, Clone)]
pub struct USub {
    pub name: String,
    pub flags: Vec<String>,
    pub arg: UProvider,
}

#[derive(Debug, Clone)]
pub struct USpec {
    pub name: String,
    pub flags: Vec<String>,
    pub subs: Vec<USub>,
    pub arg: UProvider,
}

impl From<&Spec> for USpec {
    fn from(s: &Spec) -> USpec {
        USpec {
            name: s.name.to_string(),
            flags: s.flags.iter().map(|f| f.to_string()).collect(),
            subs: s
                .subs
                .iter()
                .map(|x| USub {
                    name: x.name.to_string(),
                    flags: x.flags.iter().map(|f| f.to_string()).collect(),
                    arg: UProvider::P(x.arg),
                })
                .collect(),
            arg: UProvider::P(s.arg),
        }
    }
}

pub fn builtin_specs() -> Vec<USpec> {
    SPECS.iter().map(USpec::from).collect()
}

fn config_dir() -> std::path::PathBuf {
    std::env::var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| corpus::home().join(".config"))
        .join("intent")
}

/// User specs first (they override built-ins by name), then built-ins.
pub fn load_all() -> Vec<USpec> {
    let mut v = load_user_specs();
    v.extend(builtin_specs());
    v
}

pub fn load_user_specs() -> Vec<USpec> {
    let mut texts = Vec::new();
    let base = config_dir();
    if let Ok(s) = std::fs::read_to_string(base.join("specs.conf")) {
        texts.push(s);
    }
    if let Ok(rd) = std::fs::read_dir(base.join("specs.d")) {
        let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.extension().map(|e| e == "conf").unwrap_or(false) {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    texts.push(s);
                }
            }
        }
    }
    let mut out = Vec::new();
    for t in texts {
        out.extend(parse_spec_text(&t));
    }
    out
}

pub fn parse_uprovider(s: &str) -> Option<UProvider> {
    let s = s.trim();
    match s {
        "none" => Some(UProvider::P(Provider::None)),
        "files" => Some(UProvider::P(Provider::Files)),
        "dirs" => Some(UProvider::P(Provider::Dirs)),
        "newpath" => Some(UProvider::P(Provider::NewPath)),
        "commands" => Some(UProvider::P(Provider::Commands)),
        _ => {
            if let Some(rest) = s.strip_prefix("static:") {
                let v: Vec<String> = rest
                    .split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
                if v.is_empty() {
                    None
                } else {
                    Some(UProvider::Static(v))
                }
            } else if let Some(rest) = s.strip_prefix("cmd:") {
                let argv: Vec<String> = rest.split_whitespace().map(str::to_string).collect();
                if argv.is_empty() {
                    None
                } else {
                    Some(UProvider::Cmd(argv))
                }
            } else {
                None
            }
        }
    }
}

pub fn parse_spec_text(text: &str) -> Vec<USpec> {
    let mut out: Vec<USpec> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (kw, rest) = line
            .split_once(char::is_whitespace)
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((line, ""));
        match kw {
            "command" => {
                if let Some(name) = rest.split_whitespace().next() {
                    out.push(USpec {
                        name: name.to_string(),
                        flags: Vec::new(),
                        subs: Vec::new(),
                        arg: UProvider::P(Provider::None),
                    });
                }
            }
            "flags" => {
                if let Some(sp) = out.last_mut() {
                    sp.flags.extend(rest.split_whitespace().map(str::to_string));
                }
            }
            "arg" => {
                if let Some(sp) = out.last_mut() {
                    if let Some(p) = parse_uprovider(rest) {
                        sp.arg = p;
                    }
                }
            }
            "sub" => {
                if let Some(sp) = out.last_mut() {
                    let (name_part, clauses) = match rest.split_once(':') {
                        Some((n, c)) => (n.trim(), c),
                        None => (rest, ""),
                    };
                    let Some(name) = name_part.split_whitespace().next() else {
                        continue;
                    };
                    let mut sub = USub {
                        name: name.to_string(),
                        flags: Vec::new(),
                        arg: UProvider::P(Provider::None),
                    };
                    for cl in clauses.split(';') {
                        let cl = cl.trim();
                        if let Some(f) = cl.strip_prefix("flags") {
                            sub.flags.extend(f.split_whitespace().map(str::to_string));
                        } else if let Some(a) = cl.strip_prefix("arg") {
                            if let Some(p) = parse_uprovider(a.trim()) {
                                sub.arg = p;
                            }
                        }
                    }
                    sp.subs.push(sub);
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_specs() {
        assert!(find("git").is_some());
        assert!(find("docker").is_some());
        assert!(find("no-such-cmd-xyz").is_none());
    }

    #[test]
    fn exec_takes_containers() {
        let d = find("docker").unwrap();
        let exec = d.subs.iter().find(|s| s.name == "exec").unwrap();
        assert_eq!(exec.arg, Provider::DockerContainers);
    }

    #[test]
    fn user_spec_parser() {
        let text = "\
# my tool
command mycli
  flags --verbose -v
  arg files
  sub deploy : flags --env -f ; arg static:staging,production
  sub logs : arg cmd:mycli list-services
  sub status

command other
  arg dirs
";
        let specs = parse_spec_text(text);
        assert_eq!(specs.len(), 2);
        let m = &specs[0];
        assert_eq!(m.name, "mycli");
        assert_eq!(m.flags, vec!["--verbose", "-v"]);
        assert_eq!(m.arg, UProvider::P(Provider::Files));
        assert_eq!(m.subs.len(), 3);
        let d = &m.subs[0];
        assert_eq!(d.name, "deploy");
        assert_eq!(d.flags, vec!["--env", "-f"]);
        assert_eq!(
            d.arg,
            UProvider::Static(vec!["staging".into(), "production".into()])
        );
        assert_eq!(
            m.subs[1].arg,
            UProvider::Cmd(vec!["mycli".into(), "list-services".into()])
        );
        assert_eq!(m.subs[2].arg, UProvider::P(Provider::None));
        assert_eq!(specs[1].arg, UProvider::P(Provider::Dirs));
    }

    #[test]
    fn builtin_conversion() {
        let all = builtin_specs();
        let git = all.iter().find(|s| s.name == "git").unwrap();
        assert!(git.subs.iter().any(|s| s.name == "checkout"));
    }
}
