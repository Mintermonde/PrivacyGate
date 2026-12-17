use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdout},
};

pub struct Run(pub PathBuf);
impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Worker {
    process: Child,
    output: BufReader<ChildStdout>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = self.process.wait();
    }
}

impl Worker {
    #[cfg(all(feature = "lab", windows))]
    pub fn start(run: &Run) -> Result<Self> {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let dir = &run.0;
        fs::create_dir(dir.join("box"))?;
        let launcher = dir.join("launch.exe");
        fs::write(&launcher, include_bytes!("../../target/rc9-launch.exe"))?;
        fs::write(
            dir.join("box/extract.exe"),
            include_bytes!("../../target/rc11-worker.exe"),
        )?;
        let root = PathBuf::from(std::env::var_os("SystemRoot").context("system")?);
        let ollama = std::env::var_os("PRIVACYGATE_LAB_OLLAMA")
            .map(PathBuf::from)
            .unwrap_or(
                PathBuf::from(std::env::var_os("LOCALAPPDATA").context("runtime")?)
                    .join("Programs/Ollama"),
            );
        let setup = Command::new(root.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .creation_flags(0x08000000)
            .env("PG_LAB_RUN", dir)
            .env("PG_LAB_OLLAMA", ollama)
            .args([
                "-NonInteractive",
                "-NoProfile",
                "-Command",
                include_str!("../../scripts/rc11-runtime.ps1"),
            ])
            .output()?;
        ensure!(setup.status.success(), "runtime");
        let mut process = Command::new(launcher)
            .creation_flags(0x08000000)
            .env_clear()
            .env("SystemRoot", root)
            .arg(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let output = BufReader::new(process.stdout.take().context("pipe")?);
        let mut worker = Self { process, output };
        ensure!(
            worker.read()? == "ISOLATED" && worker.read()? == "READY",
            "LPAC"
        );
        Ok(worker)
    }
    #[cfg(not(all(feature = "lab", windows)))]
    pub fn start(_: &Run) -> Result<Self> {
        anyhow::bail!("disabled")
    }

    fn read(&mut self) -> Result<String> {
        let mut line = String::new();
        ensure!(
            self.output.read_line(&mut line)? > 0 && line.len() < 4096,
            "worker"
        );
        Ok(line.trim().into())
    }

    pub fn ask(&mut self, system: &str, message: &str, grammar: &str) -> Result<String> {
        ensure!(
            !message.contains(['\r', '\n', '<', '>', '\t']) && message.len() <= 1024,
            "unsafe prompt"
        );
        let pipe = self.process.stdin.as_mut().context("pipe")?;
        writeln!(pipe, "{message}\n{system}\n{}", grammar.replace('\n', "\t"))?;
        pipe.flush()?;
        let reply = self.read()?;
        #[cfg(test)]
        if grammar.contains("sign ::=") {
            eprintln!(
                "intent index={:?} signs=({:?},{:?})",
                [
                    "period_comparison",
                    "unit_profit_target_cost",
                    "customer_orders_debt_ranking",
                    "margin_only",
                    "rate_scenario"
                ]
                .iter()
                .position(|v| reply.contains(v)),
                reply.contains(r#""sales":"рост""#),
                reply.contains(r#""cost":"рост""#)
            );
        } else if grammar.contains("src ::=") {
            #[derive(serde::Deserialize)]
            struct P {
                sources: Vec<String>,
                steps: Vec<String>,
            }
            if let Ok(p) = serde_json::from_str::<P>(&reply) {
                let ids: Vec<_> = p
                    .sources
                    .into_iter()
                    .chain(p.steps)
                    .map(|s| {
                        [
                            "sales",
                            "cost",
                            "profit",
                            "margin",
                            "compare",
                            "target_cost",
                            "scaled_profit",
                            "orders",
                            "debt",
                            "intersect",
                            "count",
                            "ratio",
                            "rank",
                            "top",
                            "sum",
                            "change_sales",
                            "change_cost",
                            "cost_share",
                            "complement",
                        ]
                        .iter()
                        .position(|v| Some(*v) == s.split('(').next())
                    })
                    .collect();
                eprintln!("node IDs={ids:?}");
            }
        }
        Ok(reply)
    }
}
