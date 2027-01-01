#!/usr/bin/env python3
# Purpose: Drive LLDB through the SB API for Periscope.
# Rationale: The e200 toolchain now ships liblldb and Python bindings, so the GUI can use structured requests instead of CLI echo framing.
# Reference: Req: IRS-001, plans/20261225_193609_board-hil-dual-servers.md
# Reference: Req: SSS-020, plans/20261225_193609_board-hil-dual-servers.md

import json
import os
import sys
import threading
import traceback

import lldb


def reply(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def event(obj):
    reply(obj)


class Worker:
    def __init__(self):
        self.debugger = None
        self.target = None
        self.process = None
        self.listener = None
        self.selected_frame = 0
        self.debug_paths = None
        self._stop = threading.Event()
        self._thread = None

    def start(self):
        lldb.SBDebugger.Initialize()
        self.debugger = lldb.SBDebugger.Create()
        self.debugger.SetAsync(True)
        self.listener = self.debugger.GetListener()
        self._thread = threading.Thread(target=self._pump, name="lldb-events", daemon=True)
        self._thread.start()

    def shutdown(self):
        self._stop.set()
        if self.process and self.process.IsValid() and self.process.GetState() not in (
            lldb.eStateDetached,
            lldb.eStateExited,
            lldb.eStateInvalid,
        ):
            self.process.Kill()
        if self.debugger:
            lldb.SBDebugger.Destroy(self.debugger)
            self.debugger = None
        lldb.SBDebugger.Terminate()

    def _pump(self):
        while not self._stop.is_set():
            ev = lldb.SBEvent()
            if not self.listener.WaitForEvent(1, ev):
                continue
            if not lldb.SBProcess.EventIsProcessEvent(ev):
                continue
            state = lldb.SBProcess.GetStateFromEvent(ev)
            if state == lldb.eStateRunning:
                event({"event": "running"})
            elif state == lldb.eStateStopped:
                event({"event": "stopped"})
            elif state in (lldb.eStateExited, lldb.eStateDetached):
                why = "exited" if state == lldb.eStateExited else "detached"
                event({"event": "exited", "why": why})

    # Purpose: The name that the debug information has for a file on this computer.
    # Rationale: LLDB compares paths as text, so a folder reached through a symbolic link would match no code.
    # An ELF built in a folder that is not on this computer is matched by the end of the path, if only one file fits best.
    # Reference: Req: SSS-032, plans/20261223_114633_periscope-egui-lldb-frontend.md
    def _debug_path(self, path):
        if self.debug_paths is None:
            self.debug_paths = {}
            for module in self.target.module_iter():
                for unit in module.compile_unit_iter():
                    name = unit.GetFileSpec().fullpath
                    if name:
                        self.debug_paths.setdefault(os.path.realpath(name), name)
        real = os.path.realpath(path)
        if real in self.debug_paths:
            return self.debug_paths[real]
        gone = [n for n in self.debug_paths.values() if not os.path.exists(n)]
        scored = [(self._common_end(real, n), n) for n in gone]
        best = max((s for s, _ in scored), default=0)
        fits = [n for s, n in scored if s == best]
        return fits[0] if best > 0 and len(fits) == 1 else path

    @staticmethod
    def _common_end(a, b):
        n = 0
        for x, y in zip(reversed(a.split(os.sep)), reversed(b.split(os.sep))):
            if x != y:
                break
            n += 1
        return n

    def _error(self, err):
        if err is None:
            return "unknown LLDB error"
        text = err.GetCString()
        return text if text else "LLDB error"

    def _frame(self):
        if not self.process or not self.process.IsValid():
            return None
        thread = self.process.GetSelectedThread()
        if not thread or not thread.IsValid():
            return None
        idx = self.selected_frame if self.selected_frame < thread.GetNumFrames() else 0
        return thread.GetFrameAtIndex(idx)

    def _frame_info(self, frame, index):
        le = frame.GetLineEntry()
        spec = le.GetFileSpec() if le and le.IsValid() else None
        path = None
        line = None
        if spec and spec.IsValid():
            directory = spec.GetDirectory() or ""
            name = spec.GetFilename() or ""
            path = os.path.join(directory, name) if directory else name
            line = le.GetLine()
        return {
            "index": index,
            "pc": frame.GetPC(),
            "function": frame.GetFunctionName() or "",
            "file": path,
            "line": line,
        }

    def handle(self, req):
        op = req.get("op")
        if op == "create_target":
            err = lldb.SBError()
            self.target = self.debugger.CreateTarget(req["elf"], None, None, True, err)
            if not self.target or not self.target.IsValid() or err.Fail():
                return {"ok": False, "error": self._error(err) or "cannot create target"}
            return {"ok": True}
        if op == "source_map":
            cmd = 'settings append target.source-map "{}" "{}"'.format(req["from"], req["to"])
            return self._command(cmd)
        if op == "breakpoint_set":
            bp = self.target.BreakpointCreateByLocation(self._debug_path(req["file"]), int(req["line"]))
            return {
                "ok": True,
                "breakpoint": bp.GetID(),
                "locations": bp.GetNumLocations(),
            }
        # Purpose: Delete by the LLDB breakpoint number.
        # Rationale: Every request already carries a sequence number in "id", so the breakpoint number uses its own field.
        if op == "breakpoint_delete":
            ok = self.target.BreakpointDelete(int(req["breakpoint"]))
            return {"ok": bool(ok)}
        if op == "connect":
            err = lldb.SBError()
            url = "connect://{}".format(req["target"])
            self.process = self.target.ConnectRemote(self.listener, url, "gdb-remote", err)
            if err.Fail() or not self.process or not self.process.IsValid():
                return {"ok": False, "error": self._error(err) or "cannot attach"}
            return {"ok": True, "state": self.debugger.StateAsCString(self.process.GetState())}
        if op == "continue":
            err = self.process.Continue()
            return {"ok": err.Success(), "error": None if err.Success() else self._error(err)}
        if op == "interrupt":
            err = self.process.Stop()
            return {"ok": err.Success(), "error": None if err.Success() else self._error(err)}
        if op == "step":
            thread = self.process.GetSelectedThread()
            kind = req["kind"]
            if kind == "over":
                thread.StepOver()
            elif kind == "into":
                thread.StepInto()
            elif kind == "out":
                thread.StepOut()
            elif kind == "inst":
                thread.StepInstruction(False)
            else:
                return {"ok": False, "error": "unknown step kind"}
            return {"ok": True}
        if op == "detach":
            if self.process and self.process.IsValid():
                err = self.process.Detach()
                return {"ok": err.Success(), "error": None if err.Success() else self._error(err)}
            return {"ok": True}
        if op == "kill":
            if self.process and self.process.IsValid():
                err = self.process.Kill()
                return {"ok": err.Success(), "error": None if err.Success() else self._error(err)}
            return {"ok": True}
        if op == "select_frame":
            self.selected_frame = int(req["index"])
            thread = self.process.GetSelectedThread()
            thread.SetSelectedFrame(self.selected_frame)
            return {"ok": True}
        if op == "snapshot":
            return self._snapshot()
        if op == "evaluate":
            return self._evaluate(req["expr"])
        if op == "inspect":
            return self._inspect(req)
        if op == "memory":
            return self._memory(req["expr"], int(req["count"]))
        if op == "command":
            return self._command(req["cmd"])
        if op == "quit":
            return {"ok": True, "quit": True}
        return {"ok": False, "error": "unknown op {}".format(op)}

    def _command(self, cmd):
        result = lldb.SBCommandReturnObject()
        self.debugger.GetCommandInterpreter().HandleCommand(cmd, result)
        text = (result.GetOutput() or "") + (result.GetError() or "")
        return {"ok": result.Succeeded(), "text": text, "error": None if result.Succeeded() else text.strip()}

    def _snapshot(self):
        if not self.process or not self.process.IsValid():
            return {"ok": False, "error": "no process"}
        thread = self.process.GetSelectedThread()
        frames = []
        for i in range(thread.GetNumFrames()):
            frames.append(self._frame_info(thread.GetFrameAtIndex(i), i))
        frame = self._frame()
        registers = []
        locals_ = []
        if frame and frame.IsValid():
            # Purpose: Read the general register set for the Registers tab.
            # Rationale: Walking every SPR through SBValue.GetRegisters makes the e200 QEMU gdb stub crash on the next detach or kill.
            # Reference: Req: SSS-041, plans/20261223_114633_periscope-egui-lldb-frontend.md
            for group in frame.GetRegisters():
                if group.GetName() != "general":
                    continue
                for i in range(group.GetNumChildren()):
                    reg = group.GetChildAtIndex(i)
                    registers.append("{} = {}".format(reg.GetName(), reg.GetValue() or ""))
            for var in frame.GetVariables(True, True, False, True):
                locals_.append(self._local_line(var))
        return {
            "ok": True,
            "frames": frames,
            "registers": "\n".join(registers),
            "locals": "\n".join(locals_),
        }

    def _eval_options(self):
        opts = lldb.SBExpressionOptions()
        opts.SetIgnoreBreakpoints(True)
        opts.SetTryAllThreads(False)
        opts.SetTrapExceptions(False)
        opts.SetTimeoutInMicroSeconds(500000)
        if hasattr(opts, "SetAllowSideEffects"):
            opts.SetAllowSideEffects(False)
        return opts

    def _eval_value(self, expr):
        frame = self._frame()
        opts = self._eval_options()
        if frame and frame.IsValid():
            return frame.EvaluateExpression(expr, opts)
        if self.target and self.target.IsValid():
            return self.target.EvaluateExpression(expr, opts)
        return None

    def _value_text(self, value):
        if value is None or not value.IsValid():
            return ""
        return value.GetValue() or value.GetSummary() or ""

    def _kind(self, value):
        typ = value.GetType()
        if typ and typ.IsValid():
            if typ.IsArrayType():
                return "array"
            if typ.IsPointerType():
                return "pointer"
            name = typ.GetCanonicalType().GetName() or ""
            if value.GetNumChildren() > 0 and not typ.IsPointerType():
                basic = typ.GetCanonicalType().GetBasicType()
                if basic == lldb.eBasicTypeInvalid:
                    return "struct"
        if value.GetNumChildren() > 0 and (value.MightHaveChildren() or value.GetType().IsArrayType()):
            return "array" if value.GetType().IsArrayType() else "struct"
        return "scalar"

    def _local_line(self, var):
        name = var.GetName() or ""
        if self._kind(var) == "array":
            return "{} = array[{}]".format(name, var.GetNumChildren())
        return "{} = {}".format(name, self._value_text(var))

    def _evaluate(self, expr):
        value = self._eval_value(expr)
        if value is None:
            return {"ok": False, "error": "no target"}
        err = value.GetError()
        if err.Fail():
            return {"ok": False, "error": self._error(err), "text": self._error(err)}
        text = "{} = {}".format(expr, self._value_text(value))
        return {"ok": True, "text": text, "value": value.GetValue()}

    # Purpose: Evaluate a hover expression and, for an array name, return a window of indexed elements.
    # Rationale: Hover must not run inferior calls, and arrays are shown as name[i] rather than a pointer dump.
    # Reference: Req: IRS-021, plans/20261231_201952_hover-variable-values.md
    # Reference: Req: SSS-034, plans/20261231_201952_hover-variable-values.md
    def _inspect(self, req):
        expr = req.get("expr") or ""
        span = int(req.get("span") or 5)
        want_array = bool(req.get("array"))
        value = self._eval_value(expr)
        if value is None:
            return {"ok": False, "error": "no target", "text": "no target"}
        err = value.GetError()
        if err.Fail():
            msg = self._error(err)
            return {"ok": False, "error": msg, "text": msg, "expr": expr}
        kind = self._kind(value)
        typ = value.GetType().GetName() if value.GetType() else ""
        text_val = self._value_text(value)
        summary = value.GetSummary() or ""
        reply = {
            "ok": True,
            "expr": expr,
            "type": typ or "",
            "value": text_val,
            "summary": summary,
            "kind": kind,
            "text": "{} = {}".format(expr, text_val),
        }
        if kind == "array" and want_array:
            length = value.GetNumChildren()
            has_index = req.get("index") is not None or bool(req.get("index_expr"))
            center = 0
            if req.get("index") is not None:
                center = int(req["index"])
            elif req.get("index_expr"):
                iv = self._eval_value(str(req["index_expr"]))
                if iv is None or iv.GetError().Fail():
                    msg = self._error(iv.GetError()) if iv is not None else "no target"
                    return {"ok": False, "error": msg, "text": msg, "expr": expr}
                try:
                    center = int(iv.GetValueAsSigned())
                except Exception:
                    try:
                        center = int(self._value_text(iv), 0)
                    except ValueError:
                        return {"ok": False, "error": "cannot read index {}".format(req["index_expr"]), "text": "cannot read index"}
            if length <= 0:
                reply["length"] = 0
                reply["items"] = []
                return reply
            if has_index:
                if center < 0:
                    center = 0
                if center >= length:
                    center = length - 1
                start = max(0, center - span)
                end = min(length, center + span + 1)
                highlight = center
            else:
                start = 0
                end = min(length, span * 2 + 1)
                highlight = None
            items = []
            for i in range(start, end):
                child = value.GetChildAtIndex(i)
                items.append({
                    "index": i,
                    "value": self._value_text(child),
                    "highlight": highlight is not None and i == highlight,
                })
            reply["length"] = length
            reply["center"] = highlight
            reply["items"] = items
            reply["text"] = "{} = array[{}]".format(expr, length)
            return reply
        children = []
        n = min(value.GetNumChildren(), 8)
        if kind in ("struct", "pointer") and n > 0:
            if kind == "pointer":
                deref = value.Dereference()
                if deref and deref.IsValid() and not deref.GetError().Fail():
                    children.append({
                        "name": "*{}".format(expr),
                        "type": deref.GetType().GetName() if deref.GetType() else "",
                        "value": self._value_text(deref),
                    })
                    n = min(deref.GetNumChildren(), 7)
                    for i in range(n):
                        ch = deref.GetChildAtIndex(i)
                        children.append({
                            "name": ch.GetName() or "[{}]".format(i),
                            "type": ch.GetType().GetName() if ch.GetType() else "",
                            "value": self._value_text(ch),
                        })
                reply["children"] = children
                return reply
            for i in range(n):
                ch = value.GetChildAtIndex(i)
                children.append({
                    "name": ch.GetName() or "[{}]".format(i),
                    "type": ch.GetType().GetName() if ch.GetType() else "",
                    "value": self._value_text(ch),
                })
        reply["children"] = children
        return reply

    def _memory(self, expr, count):
        addr = None
        text = expr.strip()
        if text.startswith("0x"):
            addr = int(text, 16)
        elif text.startswith("$"):
            frame = self._frame()
            if frame and frame.IsValid():
                reg = frame.FindRegister(text[1:])
                if reg and reg.IsValid():
                    addr = int(reg.GetValueAsUnsigned())
        if addr is None:
            ev = self._evaluate(text)
            if not ev.get("ok"):
                return ev
            raw = ev.get("value") or ""
            try:
                addr = int(raw, 0)
            except ValueError:
                return {"ok": False, "error": "cannot resolve {}".format(expr), "text": ev.get("text")}
        err = lldb.SBError()
        buf = self.process.ReadMemory(addr, count, err)
        if err.Fail():
            return {"ok": False, "error": self._error(err), "text": self._error(err)}
        lines = []
        data = buf if isinstance(buf, (bytes, bytearray)) else bytes(buf or b"")
        for off in range(0, len(data), 16):
            chunk = data[off : off + 16]
            hexbytes = " ".join("{:02x}".format(b) for b in chunk)
            lines.append("0x{:08x}: {}".format(addr + off, hexbytes))
        return {"ok": True, "text": "\n".join(lines)}


def main():
    worker = Worker()
    worker.start()
    reply({"event": "ready", "version": worker.debugger.GetVersionString().splitlines()[0]})
    try:
        for line in sys.stdin:
            line = line.strip()
            if not line:
                continue
            req = json.loads(line)
            try:
                result = worker.handle(req)
            except Exception as exc:
                result = {"ok": False, "error": str(exc), "trace": traceback.format_exc()}
            result["id"] = req.get("id")
            reply(result)
            if result.get("quit"):
                break
    finally:
        worker.shutdown()


if __name__ == "__main__":
    main()
