#!/usr/bin/env python3
"""Deterministic synthetic fixture generator for adaptive table and code scrolling."""
from hashlib import sha256
import json
from pathlib import Path
import sys

START="BLUE HARBOR START"
END="BLUE HARBOR END"
NUM="COUNT"
URL_TAIL="COBALTTAIL"
EXTREME_TAIL="EXTREMETAIL"
EXTREME_COUNT="FAR COUNT"
LAST_COLUMN="LAST CEDAR"
CODE_TAIL="CODE HARBOR TAIL"

ORDINARY_TEXT=(
    START+" 这是一个在狭窄预览区应逐行换行的中文长文单元格，列宽变化不应该挤没右边的简短数值。"
    " Reflow the long description across several readable lines and keep the number visible, not a hidden edge. "
    "再补一段内容检查混合字宽、不丢行、文本可以仍然选中与复制。 "+END
)
TOKEN_URL="https://example.invalid/"+("cerulean"*22)+"-"+URL_TAIL
COLUMNS=[f"Row C{i:02d}" for i in range(1,19)]+["FINAL"]
COLUMN_VALUES=[f"Short {i:02d}" for i in range(1,19)]+[LAST_COLUMN]


def tabular(headers,rows, numeric=True):
    forbidden=lambda s:"|" in s or "\n" in s
    assert all(not forbidden(c) for c in headers)
    assert all(len(row)==len(headers) and all(not forbidden(c) for c in row) for row in rows)
    return "\n".join([
        "| "+" | ".join(headers)+" |",
        "| "+" | ".join(["---"]*(len(headers)-1)+(["---:"] if numeric else ["---"]))+" |",
        *["| "+" | ".join(row)+" |" for row in rows],
    ])+"\n\n"


def files():
    hdr=["ID","DESCRIPTION",NUM]
    ordinary=tabular(hdr,[["AX",ORDINARY_TEXT,"42"],["BX","A short reference row","17"]])
    url=tabular(hdr,[["UA",f"[{TOKEN_URL}]({TOKEN_URL})","42"],["UB","A short reference row","17"]])
    extreme_token="https://example.invalid/"+("cerulean"*256)+"-"+EXTREME_TAIL
    extreme=tabular(hdr,[["EA",f"[{extreme_token}](https://example.invalid/short-control-target)",EXTREME_COUNT],["EB","Short control","17"]])
    code=(
        "# Code Scroll Control\n\n"
        "```text\nCODE HARBOR HEAD "
        +"continuously long code payload not intended to wrap "*16
        +CODE_TAIL+"\n```\n\n"
    )
    ordinary_doc="# Ordinary Table\n\n"+ordinary+"## Preserve Reading Anchor\n\nAfter ordinary table.\n"
    far_rows=[["A00",ORDINARY_TEXT,"42"],["A01","A short reference row","17"]] + [
        [f"V{i:03d}",
         ("远处行还应保留实际换行与整列定位。 Follow this long off-screen row through width changes. "
          if i % 7==0 else "A short body entry. ")
         +("TABLE ANCHOR CENTRE" if i==57 else f"VIRTUAL ROW {i:03d}"),
         f"{i:02d}"] for i in range(2,104)
    ]
    filler="".join(
        f"## Virtual Section {i:02d}\n\n" + ("A synthetic long virtual layout section preserving characters and source offsets. "*22) + "\n\n"
        for i in range(50)
    )
    windowed="# Windowed Table\n\n"+tabular(hdr,far_rows)+filler+"\n# END OF VIRTUAL DOCUMENT\n"
    return {
        "ordinary.md":ordinary_doc,
        "url.md":"# Long URL Table\n\n"+url,
        "extreme-token.md":"# Pathological Token Fallback\n\n"+extreme,
        "many-columns.md":"# Many Columns Fallback\n\n"+tabular(COLUMNS,[COLUMN_VALUES],False),
        "code.md":code,
        "code-with-table.md":code+"## Ordinary Table Below Code\n\n"+ordinary,
        "windowed.md":windowed,
    }


def create(output):
    output.mkdir(mode=0o700)
    manifest={}
    for name,source in files().items():
        body=source.encode("utf-8")
        path=output/name
        path.write_bytes(body)
        manifest[name]={"bytes":len(body),"sha256":sha256(body).hexdigest(),
                        "headings":sum(line.startswith("#") for line in source.splitlines()),
                        "table_rows":sum(line.startswith("|") for line in source.splitlines())}
        assert path.read_bytes()==body
    assert manifest["ordinary.md"]["bytes"]<8*1024
    assert manifest["url.md"]["bytes"]<8*1024
    w=manifest["windowed.md"]
    assert 64*1024<w["bytes"]<500*1024 and w["headings"]>32 and w["table_rows"]>32
    (output/"manifest.json").write_text(json.dumps(manifest,indent=2)+"\n")
    return manifest


if __name__=="__main__":
    print(json.dumps(create(Path(sys.argv[1]).resolve()),indent=2))
