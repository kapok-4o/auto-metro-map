"""Lay out a metro network and render the resulting map as SVG."""

import json
from functools import cache
from importlib.resources import files

import wasmtime

__all__ = [
    "layout", "layout_bytes", "render",
    "MetroMapError", "LayoutError", "RenderError", "EngineError",
]


class MetroMapError(Exception):
    """Base class for errors reported by this binding."""


class LayoutError(MetroMapError):
    """A rejected network or layout, with the engine's diagnostics."""

    def __init__(self, message, code=None, hard_errors=None, *, station=None, directions=None):
        super().__init__(message)
        self.code = code
        self.hard_errors = hard_errors or {}
        self.station = station
        self.directions = directions


class RenderError(MetroMapError):
    """The map or rendering options were rejected."""


class EngineError(MetroMapError):
    """The engine could not run or returned an invalid response."""


@cache
def _module():
    engine = wasmtime.Engine()
    wasm = files(__package__).joinpath("metro.wasm").read_bytes()
    return engine, wasmtime.Module(engine, wasm)


def _call(method, request):
    try:
        data = json.dumps(request, ensure_ascii=False, allow_nan=False,
                          separators=(",", ":")).encode("utf-8")
    except (TypeError, ValueError) as exc:
        error = LayoutError if method == "layout" else RenderError
        raise error(str(exc)) from exc

    # The guest owns both buffers. Share compiled code, never a live instance.
    if len(data) > 0x7fff_ffff:
        raise EngineError("request exceeds the Wasm vector size limit")
    try:
        engine, module = _module()
        with wasmtime.Store(engine) as store:
            exports = wasmtime.Instance(store, module, []).exports(store)
            memory = exports["memory"]
            # Wasmtime exposes wasm32 addresses as signed i32 values.
            ptr = exports["alloc"](store, len(data)) & 0xffff_ffff
            if not ptr or ptr + len(data) > memory.data_len(store):
                raise EngineError("invalid Wasm input buffer")
            memory.write(store, data, ptr)
            out = exports[method](store, ptr, len(data)) & 0xffff_ffff
            size = exports["result_len"](store) & 0xffff_ffff
            # Layout can grow memory. Check the new bounds before copying out.
            if not out or not size or out + size > memory.data_len(store):
                raise EngineError("invalid Wasm result buffer")
            return bytes(memory.read(store, out, out + size))
    except (OSError, KeyError, wasmtime.WasmtimeError, wasmtime.Trap) as exc:
        raise EngineError(str(exc)) from exc


def _response(raw):
    try:
        result = json.loads(raw.decode("utf-8"))
    except ValueError as exc:
        raise EngineError("invalid UTF-8 JSON from the engine") from exc
    if not isinstance(result, dict):
        raise EngineError("expected a JSON object from the engine")
    return result


def _layout(network, options):
    request = {"network": network}
    if options is not None:
        request["options"] = options
    raw = _call("layout", request)
    result = _response(raw)
    if "error" in result:
        raise LayoutError(result["error"], result.get("code"), result.get("hard_errors"),
                          station=result.get("station"), directions=result.get("directions"))
    return raw, result


def layout(network: dict, options: dict | None = None) -> dict:
    """Compute a map. Optional station_groups lists marker indices per split stop."""
    return _layout(network, options)[1]


def layout_bytes(network: dict, options: dict | None = None) -> bytes:
    """Return the engine's exact UTF-8 map JSON, preserving number formatting."""
    return _layout(network, options)[0]


def render(drawing: dict, *, dark: bool = False, text_size: float | None = None,
           style: str | None = None, stop_marker: str | None = None) -> str:
    """Render a map without modifying it. Text size is in grid cells."""
    if not isinstance(drawing, dict):
        raise RenderError("expected a map dictionary")
    request = {**drawing, "dark": dark, "text_size": text_size}
    if style is not None:
        request["style"] = style
    if stop_marker is not None:
        request["stop_marker"] = stop_marker
    raw = _call("render", request)
    if not raw.startswith(b"<svg"):
        result = _response(raw)
        if "error" in result:
            raise RenderError(result["error"])
        raise EngineError("expected SVG from the engine")
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise EngineError("invalid UTF-8 SVG from the engine") from exc
