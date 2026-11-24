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


@ocr.get("/status")
def ocr_status() -> dict:
    """How much has been recognised, and what is being recognised now."""
    status = ocr_worker.status()
    store = state.get_ocr_store()
    status["engine_ready"] = ocr_worker.engine.available
    status["engine_error"] = ocr_worker.engine.load_error
    status["documents_known"] = len(store.known_paths())
    return status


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
