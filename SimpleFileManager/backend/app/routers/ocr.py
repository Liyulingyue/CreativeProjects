"""The OCR: reading the words off the scanned documents.

The endpoints are the picture index's, with the same rules: starting
and stopping is the administrator's business, because it decides who
gets the machine's cores.
"""

from fastapi import APIRouter, Depends, HTTPException
from pydantic import BaseModel

from ..deps import state
from ..ocr_worker import ocr_worker
from ..routers.auth import require_admin

ocr = APIRouter(prefix="/api/ocr", tags=["ocr"])


class StartOcr(BaseModel):
    limit: int = 0


class RecogniseOne(BaseModel):
    path: str


@ocr.get("/status")
def ocr_status() -> dict:
    """How much has been recognised, and what is being recognised now."""
    status = ocr_worker.status()
    store = state.get_ocr_store()
    status["engine_ready"] = ocr_worker.engine.available
    status["engine_error"] = ocr_worker.engine.load_error
    status["documents_known"] = len(store.known_paths())
    # The files that have been read, so that the person can look at
    # what came out of them.
    status["recognised"] = store.documents(limit=20)
    return status


@ocr.get("/document")
def ocr_document(path: str) -> dict:
    """What the OCR read out of one file.

    The person who waited for the recognition wants to see it: whether
    the pages were read at all, and what the words were. The words are
    the file's words, so whoever may read the file may read this.
    """
    from ..deps import resolve_under_root, state

    try:
        target = resolve_under_root(path, "read")
    except Exception:
        raise HTTPException(status_code=404, detail=f"找不到这个文件：{path}")
    if not target.is_file():
        raise HTTPException(status_code=404, detail=f"找不到这个文件：{path}")
    store = state.get_ocr_store()
    row = store.get(str(target))
    if row is None:
        return {"path": str(target), "status": "none", "text": "", "pages": 0}
    return {
        "path": str(target),
        "status": row.get("status", "done"),
        "text": row.get("text", ""),
        "pages": row.get("pages", 0),
        "chars": row.get("chars", 0),
    }


@ocr.post("/recognise")
def ocr_recognise(body: RecogniseOne, _admin=Depends(require_admin)) -> dict:
    """Recognise one file, now.

    The worker picks the documents it thinks are worth reading. This
    is for the ones it does not: a photograph of a document that does
    not look like one, a scan with a text layer but a page that was
    never read.
    """
    from ..deps import resolve_under_root, state
    from ..ocr_worker import OcrError, OcrUnavailable

    try:
        target = resolve_under_root(body.path, "read")
    except Exception:
        return {"success": False, "error": f"找不到这个文件：{body.path}"}
    if not target.is_file():
        return {"success": False, "error": f"找不到这个文件：{body.path}"}
    if not ocr_worker.engine.available:
        raise HTTPException(
            status_code=503,
            detail=ocr_worker.engine.load_error or "OCR 用不了",
        )
    try:
        ocr_worker.recognise_now(target)
    except OcrUnavailable as e:
        return {"success": False, "error": str(e)}
    except OcrError as e:
        return {"success": False, "error": str(e)}
    return {"success": True, "path": str(target)}


@ocr.post("/start")
def ocr_start(body: StartOcr, _admin=Depends(require_admin)) -> dict:
    """Start recognising the scanned documents."""
    if not ocr_worker.engine.available:
        raise HTTPException(
            status_code=503,
            detail=ocr_worker.engine.load_error or "OCR 用不了",
        )
    return ocr_worker.start(limit=body.limit)


@ocr.post("/pause")
def ocr_pause(_admin=Depends(require_admin)) -> dict:
    """Stop for now and give the cores back."""
    return ocr_worker.pause()


@ocr.post("/resume")
def ocr_resume(_admin=Depends(require_admin)) -> dict:
    return ocr_worker.resume()


@ocr.post("/stop")
def ocr_stop(_admin=Depends(require_admin)) -> dict:
    return ocr_worker.stop()
