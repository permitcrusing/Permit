"""Static checks, optionally compare with the output of the Rust exporter."""
from pathlib import Path
import json
import re
import sys

root=Path(__file__).resolve().parents[1]
spec=json.loads((root/"openapi.json").read_text(encoding="utf-8"))
rs=(root/"gateway/src/main.rs").read_text(encoding="utf-8")

def signatures(document):
    schemas=document["components"]["schemas"]
    schemes=document["components"]["securitySchemes"]
    refs=re.findall(r'"\$ref":\s*"#/components/schemas/([^"]+)"',json.dumps(document))
    assert set(refs) <= set(schemas),set(refs)-set(schemas)
    out={}
    for path,ops in document["paths"].items():
        for method,op in ops.items():
            security=op.get("security",[])
            assert all(set(s)<=set(schemes) for s in security)
            params={p["name"] for p in op.get("parameters",[]) if p["in"]=="path" and p["required"]}
            assert params==set(re.findall(r"{(\w+)}",path)),path
            if path.startswith("/api/") and "/legal/" not in path:
                assert security==[{"bearer":[]}],path
            if "requestBody" in op:
                assert "user_id" not in str(op["requestBody"])
            out[path,method]=(op["operationId"],security,sorted(op["responses"]),bool(op.get("requestBody")))
    return out

expected=signatures(spec)
assert len(expected)==18
assert spec["components"]["schemas"]["Connect"]["properties"]["api_key"]["writeOnly"]
assert "api_key" not in spec["components"]["schemas"]["ProviderView"]["properties"]
paths=set((p,m) for m,p in re.findall(r'#\[utoipa::path\(\s*(\w+)\s*,\s*path\s*=\s*"([^"]+)"',rs))
assert paths==set(expected),paths^set(expected)
for name,_,_,_ in expected.values():
    assert f"routes!({name})" in rs and f"async fn {name}(" in rs
if len(sys.argv)>1:
    actual=signatures(json.loads(Path(sys.argv[1]).read_text(encoding="utf-8-sig")))
    assert actual==expected,{p:(v,actual.get(p)) for p,v in expected.items() if v!=actual.get(p)}
print(f"API contract: {len(expected)} operations, {len(spec['components']['schemas'])} schemas")
