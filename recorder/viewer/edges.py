"""Run recorder reference tests and check their private tiny movies in UL Play."""
from pathlib import Path
import argparse, os, shutil, subprocess as sp, tempfile
parser=argparse.ArgumentParser()
parser.add_argument("source",type=Path,help="path to the extracted recorder directory")
parser.add_argument("player",type=Path,help="path to the matching ul-play.html")
args=parser.parse_args()
source=args.source.resolve()
with tempfile.TemporaryDirectory() as tmp:
    folder=Path(tmp)
    inputs=folder/"inputs"
    inputs.mkdir()
    private=folder/"recorder"
    shutil.copytree(source,private,ignore=shutil.ignore_patterns("target","__pycache__",".git"))
    test=private/"tests/roundtrip.rs"
    needle="fn decode(mkv: &[u8], expected: &[u8], label: &str) {"
    code=test.read_text()
    assert code.count(needle)==1
    # Capture a copy of each test fixture before the original RGB check.
    test.write_text(code.replace(needle,needle+'''
    let dest = std::path::PathBuf::from(std::env::var_os("UL_PLAY_FIXTURES").unwrap());
    fs::write(dest.join(format!("{label}.mkv")), mkv).unwrap();
    '''))
    sp.run(["cargo","test","--release","--locked","--offline","--test","roundtrip","--","--include-ignored","--test-threads=1"],cwd=private,check=True,
           env=dict(os.environ,UL_PLAY_FIXTURES=str(inputs)))
    files=sorted(inputs.glob("*.mkv"))
    assert len(files)>=6
    for item in files:
        print(item.name,flush=True)
        sp.run(["node",Path(__file__).with_name("check.mjs"),args.player,item,"all","negative"],check=True)
    print("Checked",len(files),"complete movies from the Rust tests")
