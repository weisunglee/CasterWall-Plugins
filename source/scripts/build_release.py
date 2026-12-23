import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]


def path_maps(target_dir):
    home = Path.home()
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
    cargo = Path(os.environ.get("CARGO_HOME", home / ".cargo"))
    rustup = Path(os.environ.get("RUSTUP_HOME", home / ".rustup"))
    roots = [
        (home, "build-home"),
        (rustup, "rustup"),
        (cargo, "cargo"),
        (sysroot, "rust-toolchain"),
        (ROOT, "."),
        (target_dir, "build-target"),
        (os.environ.get("CARGO_BUILD_BUILD_DIR"), "build-output"),
    ]
    maps = {}
    for path, label in roots:
        if path:
            for absolute in (Path(path).absolute(), Path(path).resolve()):
                for separator in ("/", "\\"):
                    maps[absolute.as_posix().replace("/", separator)] = label
    return sorted(maps.items(), key=lambda pair: len(pair[0]))


def check_cargo_config(command, env):
    if "RUSTFLAGS" in env or "CARGO_ENCODED_RUSTFLAGS" in env:
        return
    cwd = Path.cwd()
    cargo_home = Path(env.get("CARGO_HOME", Path.home() / ".cargo"))
    locations = [cargo_home, *(path / ".cargo" for path in (cwd, *cwd.parents))]
    if "tauri" in command:
        locations.append(cwd / "src-tauri/.cargo")
    if any(arg == "--config" or arg.startswith("--config=") for arg in command) and "tauri" not in command:
        raise ValueError("Cannot combine Cargo --config rustflags with release remapping. Supply the effective flags in RUSTFLAGS.")
    if any(os.path.lexists(folder / name) for folder in locations for name in ("config", "config.toml")):
        raise ValueError("Cannot combine Cargo config rustflags with release remapping. Supply the effective flags in RUSTFLAGS.")


def build(command, stdout=None):
    command = list(map(os.fspath, command))
    command = [shutil.which(command[0]) or command[0], *command[1:]]
    env = os.environ.copy()
    target = command[command.index("--target") + 1]
    target_dir = (command[command.index("--target-dir") + 1] if "--target-dir" in command
                  else env.get("CARGO_TARGET_DIR") or env.get("CARGO_BUILD_TARGET_DIR"))
    maps = path_maps(target_dir)
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        flags = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        key = "CARGO_TARGET_" + target.upper().replace("-", "_") + "_RUSTFLAGS"
        flags = env.get("RUSTFLAGS", env.get(key, env.get("CARGO_BUILD_RUSTFLAGS", ""))).split()
    flags = [flag for flag in flags if flag]
    remaps = [f"--remap-path-prefix={path}={label}" for path, label in maps]
    windows = target.endswith("-msvc")
    if windows:
        remaps.extend(("-C", "link-arg=/PDBALTPATH:%_PDB%"))
    xwin = "cargo-xwin" in command or "xwin" in command[1:2] or Path(command[0]).stem == "cargo-xwin"
    if not xwin:
        check_cargo_config(command, env)
        env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags + remaps)
    for name in ("CFLAGS", "CXXFLAGS"):
        key = name + "_" + target.replace("-", "_")
        source = env.get(key, env.get(name, ""))
        if windows and not xwin:
            compiler = ("CC" if name == "CFLAGS" else "CXX") + "_" + target.replace("-", "_")
            env.setdefault(compiler, "clang-cl")
        prefix = "/clang:" if windows else ""
        cflags = [prefix + f"-ffile-prefix-map={path}={label}" for path, label in maps]
        quoted = " ".join(shlex.quote(flag) for flag in cflags)
        env["CC_SHELL_ESCAPED_FLAGS"] = "1"
        env[name if xwin else key] = " ".join((source, quoted)).strip()
    if not xwin:
        subprocess.run(command, env=env, check=True, stdout=stdout)
        return
    with tempfile.TemporaryDirectory() as temp:
        wrapper = Path(temp) / "release-rustc"
        launcher = shlex.join([sys.executable, str(Path(__file__).resolve()), "--rustc"])
        wrapper.write_text(f'#!/bin/sh\nexec {launcher} "$@"\n')
        wrapper.chmod(0o700)
        env["CW_RELEASE_RUSTC_WRAPPER"] = env.get("RUSTC_WRAPPER", "")
        env["CW_RELEASE_RUSTC_FLAGS"] = "\x1f".join(remaps)
        env["CW_RELEASE_RUSTC_TARGET"] = target
        env["RUSTC_WRAPPER"] = str(wrapper)
        subprocess.run(command, env=env, check=True, stdout=stdout)


def compile_rust(args):
    wrapper = os.environ["CW_RELEASE_RUSTC_WRAPPER"]
    if wrapper:
        args.insert(0, wrapper)
    if "--target" in args and args[args.index("--target") + 1] == os.environ["CW_RELEASE_RUSTC_TARGET"]:
        args.extend(os.environ["CW_RELEASE_RUSTC_FLAGS"].split("\x1f"))
    os.execvp(args[0], args)


if __name__ == "__main__":
    if "--target" not in sys.argv and "--rustc" not in sys.argv:
        sys.exit("usage: build_release.py <command> ... --target <rust-target> ...")
    if sys.argv[1] == "--rustc":
        compile_rust(sys.argv[2:])
    else:
        try:
            build(sys.argv[1:])
        except ValueError as error:
            sys.exit(str(error))
