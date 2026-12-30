"""Test worktree isolation against a disposable repository. No network or user repo."""
import os
from pathlib import Path
import subprocess
import tempfile

def main():
    with tempfile.TemporaryDirectory(prefix="relay-wt-") as tmp:
        base = Path(tmp).resolve()
        repo = base / "mirror"
        repo.mkdir()
        env = {k:v for k,v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
                   GIT_TERMINAL_PROMPT="0", GIT_ALLOW_PROTOCOL="file",
                   GIT_AUTHOR_NAME="Relay Fixture", GIT_AUTHOR_EMAIL="test@example.invalid",
                   GIT_COMMITTER_NAME="Relay Fixture", GIT_COMMITTER_EMAIL="test@example.invalid")
        def git(path, *args, ok=True):
            result = subprocess.run(["git", "-c", "core.autocrlf=false",
                   "-c", "core.hooksPath=" + str(base / "nohooks"), *args],
                   cwd=path,env=env,capture_output=True,text=True,timeout=20)
            if ok and result.returncode:
                raise RuntimeError(result.stderr)
            return result
        git(repo,"init","--template=","--initial-branch=main")
        (repo / "test.txt").write_text("baseline\n")
        git(repo,"add","test.txt")
        git(repo,"commit","-m","test: initial fixture")
        original=git(repo,"rev-parse","HEAD").stdout.strip()
        for role in ["writer","tester"]:
            path=base / role
            git(repo,"worktree","add","-b","feature/"+role,str(path),original)
            assert (path/"test.txt").read_text()=="baseline\n"
            (path/"test.txt").write_text(role+"\n")
            git(path,"add","test.txt")
            git(path,"commit","-m","test: "+role)
            assert git(path,"status","--porcelain").stdout==""
        assert (repo/"test.txt").read_text()=="baseline\n"
        assert (base/"writer"/"test.txt").read_text()=="writer\n"
        assert (base/"tester"/"test.txt").read_text()=="tester\n"
        check=base/"review"
        git(repo,"worktree","add","--detach",str(check),"feature/writer")
        trial=git(check,"merge","--no-commit","--no-ff","feature/tester",ok=False)
        assert trial.returncode==1 and git(check,"diff","--name-only","--diff-filter=U").stdout.strip()=="test.txt"
        git(check,"merge","--abort")
        assert git(repo,"rev-parse","HEAD").stdout.strip()==original
        for role in ["review","writer","tester"]:
            git(repo,"worktree","remove",str(base/role))
        assert not git(repo,"remote").stdout.strip()
        print("Isolated branches: 2. Conflicts detected: 1. Main unchanged.")

if __name__=="__main__":
    main()
