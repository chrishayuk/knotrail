"""Reuse the original streaming fixture in a disposable workspace."""

from pathlib import Path
import os, shutil

here = Path(__file__).resolve().parent
prev = here.parents[1] / "judgement" / "bulk"
# Run the same two writers with a single different internal construction index.
src = (prev / "run.py").read_text()
src = src.replace("here = Path(__file__).resolve().parent", "here = prev")
if not os.getenv("MEMORY"):
    src = src.replace(
        '    app = d / "app"',
        '''    shutil.copy(spill,p/"spill.rs")
    edit("mod.rs","mod commit;", "mod commit;\\nmod spill;")
    edit("commit.rs","let mut assembler = Assembler::new();","let mut assembler = super::spill::Spill::new()?;")
    app = d / "app"''',
    )
spill = here / "spill.rs"

fragment = here / "segment.rs"
if os.getenv("REUSE"):
    src = src.replace(
        '    app = d / "app"',
        '    text=(p/"segment.rs").read_text()\n    start=text.index("        let (mut bytes, total) = directory(&sizes);")\n    end=text.index(chr(10)+"    }",start)\n    edit("segment.rs",text[start:end],fragment.read_text())\n    app = d / "app"',
    )
exec(compile(src, str(prev / "run.py"), "exec"))
