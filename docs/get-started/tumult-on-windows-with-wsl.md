---
title: Tumult on Windows with WSL
parent: Get started
nav_order: 2.6
summary: "Run Tumult in WSL 2 on Windows: the steps, and a table of what works, what does not and what nobody tested"
---

# Tumult on Windows with WSL

Tumult is a program for Linux. WSL 2 is a real Linux inside Windows, so you
install Tumult there and open its pages in your browser on Windows.

> **The programs are tested, the demo is not.** An automatic run on a Windows
> machine of GitHub starts Tumult in WSL 2 with Ubuntu 24.04. Nobody has tried
> Docker or `make demo` there yet: the table says what we know. Does something
> not work? Please [tell us](https://github.com/mwigge/tumult/issues).

```mermaid
flowchart LR
    accTitle: Tumult in WSL 2
    accDescr: The browser on Windows opens localhost. WSL 2 passes it to the Linux distribution, where tumult, tumultd and the containers of the demo run.
    browser["Browser on Windows"] -->|localhost| wsl
    subgraph wsl["WSL 2: your Linux distribution"]
        cli[tumult]
        daemon["tumultd, with Krönika"]
        docker["Docker: the demo"]
    end
```

## Do it

1. Open PowerShell as administrator, install WSL and restart Windows. It
   needs Windows 11, or Windows 10 version 2004 or newer:

   ```powershell
   wsl --install
   ```

   Do you have WSL already? Update it, and look at the column `VERSION`:

   ```powershell
   wsl --update
   wsl --list --verbose
   ```

   It must say `2`. For a `1`, run `wsl --set-version <name> 2`.

2. Open **Ubuntu** from the Start menu. Type the rest of the commands there.
   Stay in your Linux home folder, never in `/mnt/c`:

   ```bash
   cd ~
   ```

3. Get Tumult. Choose one:

   | You want | Do this |
   |---|---|
   | The program alone, without Docker and Rust | Steps 1 to 4 of [Your own server](your-own-server.md) |
   | The demo too | Steps 4 and 5 below |

4. Install [Docker Desktop](https://docs.docker.com/desktop/features/wsl/) on
   Windows. In its **Settings > Resources > WSL integration**, turn on your
   distribution. `docker info` in Ubuntu must answer.

5. Install the build tools and [Rust](https://rustup.rs/), then Tumult:

   ```bash
   sudo apt update && sudo apt install -y build-essential git curl
   curl -sSL https://raw.githubusercontent.com/mwigge/tumult/main/install.sh | sh
   ```

   Then open <http://localhost:14318/> in your browser on Windows.

Keep the Ubuntu window open while Tumult works. WSL stops a distribution that
nobody uses, and a service does not keep it awake.

## What works

| What | What to expect | How we know |
|---|---|---|
| WSL 1 | **Does not work** for Docker and the faults of the network. It has no Linux kernel | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/compare-versions) |
| `tumult` and `tumultd` | **Works.** The first experiment runs, and the daemon starts | [Our run on Windows](https://github.com/mwigge/tumult/blob/main/.github/workflows/wsl.yml) |
| systemd on or off | **Works** both ways. Tumult does not need systemd | [Our run on Windows](https://github.com/mwigge/tumult/blob/main/.github/workflows/wsl.yml) |
| Krönika from Windows | **Works.** The daemon answers on `localhost` of Windows. We asked with `curl`, not with a browser | [Our run on Windows](https://github.com/mwigge/tumult/blob/main/.github/workflows/wsl.yml) |
| Krönika from another computer | **Does not work** without more settings: the network of WSL 2 is its own | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/networking) |
| Docker Desktop with WSL integration | **Not tested.** Docker asks for WSL 2.1.5 or newer. With the engine Docker VMM, tools in WSL get no Docker socket, so Tumult cannot use it | [Docker](https://docs.docker.com/desktop/features/wsl/) |
| Docker installed in the distribution | **Not tested.** Do not mix it with Docker Desktop. Without systemd you start it yourself | [Docker](https://docs.docker.com/desktop/features/wsl/), [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/wsl-config) |
| `make demo` | **Not tested.** It may use 11 GB. WSL gets half of the memory of Windows unless you set `memory` in `.wslconfig` | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/wsl-config) |
| A clone in `/mnt/c` | **Do not.** It is slow. By default every user may read and write each file there: the passwords in `.env` are open, and Tumult refuses a plugin folder of your own | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/file-permissions), and our run on Linux with such rights |
| The lake in `/mnt/c` | **Not tested**, and slow. Leave it in your home folder, where it is by default | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/filesystems) |
| A slow network (`tc netem`) | **Works**: a delay of the loopback interface. Loss is not tested. The kernel has both since WSL 2.5.9, so run `wsl --update` | [Our run on Windows](https://github.com/mwigge/tumult/blob/main/.github/workflows/wsl.yml), [the issue at Microsoft](https://github.com/microsoft/WSL/issues/6065), [the kernel settings](https://github.com/microsoft/WSL2-Linux-Kernel/blob/linux-msft-wsl-6.18.y/arch/x86/configs/config-wsl) |
| A blocked network (`iptables`) | **Not tested.** The kernel has the modules | [The kernel settings](https://github.com/microsoft/WSL2-Linux-Kernel/blob/linux-msft-wsl-6.18.y/arch/x86/configs/config-wsl) |
| Limits of CPU and memory (cgroups) | **Not tested.** WSL 2 mounts cgroups v2 | [Microsoft](https://learn.microsoft.com/en-us/windows/wsl/wsl-config) |
| The faults of time | **Not tested.** They change the time of one process and never the clock, which Windows sets | [Ubuntu](https://documentation.ubuntu.com/wsl/stable/explanation/time-sync/), [tumult-timewarp](../plugins/tumult-timewarp.md) |

## Next

- [Get started](index.md): the first experiment.
- [Your own server](your-own-server.md): Krönika without Docker.
