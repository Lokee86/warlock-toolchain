"""Python call-graph semantic layer."""

from __future__ import annotations

import ast

from .bindings import dotted
from .callgraph_shapes import (
    _CONTAINER_ACCESSORS,
    _EMPTY,
    TypeShape,
    _elements_from_shapes,
    _merge_shapes,
    _precedes,
    _position,
)


def _is_partial(info, method: str) -> bool:
    return (
        info.relative_level == 0 and info.target_module == "functools"
        and (info.target_name, method) in {("partial", ""), (None, "partial")}
    )


class ExpressionFlow:
    def _shadows_import(self, owner, name, imported, before):
        function = self.facts.functions.get(owner)
        if not imported and function and name in function.parameters:
            return True
        key = (owner, name)
        assignments = self._indexes.assignments_by_scope_name.get(key, ())
        loops = self._indexes.loop_bindings_by_scope_name.get(key, ())

        def shadows(node):
            return not imported or (imported.start < _position(node) < before)

        return any(shadows(a.assignment_node) for a in assignments) or any(
            shadows(binding.loop_node) for binding in loops
        )

    def _special_call(self, call, module, class_name, scope):
        reference = dotted(call.func)
        if not reference:
            return None
        name, _, method = reference.partition(".")
        _, reason = self.bindings.resolve_reference(module, class_name, name, scope)
        builtin = reference == "getattr" and reason == "builtin-target"
        if not builtin and reason != "external-target":
            return None
        owner = scope or self.facts.modules.get(module)
        while owner:
            before = _position(call) if owner == scope else (float("inf"), 0)
            imports = self._indexes.imports_by_owner_binding.get((owner, name), ())
            info = next((i for i in reversed(imports) if i.start < before), None)
            if self._shadows_import(owner, name, info, before):
                return None
            if info:
                return "partial" if _is_partial(info, method) else None
            owner = self.facts.scope_parents.get(owner)
        return "getattr" if builtin else None

    def _literal_dict(self, receiver, scope, before):
        if isinstance(receiver, ast.Dict):
            return receiver, before
        if isinstance(receiver, ast.Name):
            assignments = self._indexes.assignments_by_scope_name.get((scope, receiver.id), ())
            for assignment in reversed(assignments):
                if _precedes(assignment.assignment_node, before):
                    if not assignment.branch_dependent and isinstance(assignment.value, ast.Dict):
                        return assignment.value, assignment.assignment_node
                    break
        return None, before

    def _accessor_shape(self, call, module, class_name, scope, seen):
        receiver = call.func.value
        literal, at = self._literal_dict(receiver, scope, call)
        key = call.args[0] if call.args else None
        if literal and isinstance(key, ast.Constant) and isinstance(key.value, str) and all(
            isinstance(k, ast.Constant) and isinstance(k.value, str) for k in literal.keys
        ):
            values = dict(zip((k.value for k in literal.keys), literal.values))
            if key.value in values:
                return self.expression_shape(values[key.value], module, class_name, scope, at, seen)
            element = _EMPTY
        else:
            container = self.expression_shape(receiver, module, class_name, scope, call, seen)
            element = container.element_shape()
            if not literal and element == _EMPTY:
                return _EMPTY
        if len(call.args) > 1:
            element = element.merge(
                self.expression_shape(call.args[1], module, class_name, scope, call, seen)
            )
        return element

    def expression_shape(
        self,
        expression: ast.expr | None,
        module_name: str,
        class_qname: str | None,
        scope_id: str | None,
        before: ast.AST,
        seen: set[tuple[str, str]],
    ) -> TypeShape:
        if expression is None:
            return _EMPTY
        if isinstance(expression, ast.Name):
            if class_qname and expression.id in {"self", "cls"}:
                class_id = self.facts.symbols.get(class_qname)
                if class_id is None:
                    return _EMPTY
                instance_types = self._instance_type_ids(class_id)
                return TypeShape(
                    direct=instance_types,
                    callables=instance_types if expression.id == "cls" else frozenset(),
                )
            local = self._local_shape(
                expression.id,
                module_name,
                class_qname,
                scope_id,
                before,
                seen,
            )
            if local != _EMPTY:
                return local
            imported = self._imported_value_shape(
                expression.id,
                module_name,
                scope_id,
                seen,
            )
            if imported != _EMPTY:
                return imported
            target_id, reason = self.bindings.resolve_reference(
                module_name,
                class_qname,
                expression.id,
                scope_id,
            )
            if target_id:
                return self._shape_for_reference(target_id)
            if reason in {"builtin-target", "external-target", "dynamic-target"}:
                return TypeShape(runtime_reasons=frozenset({reason}))
            return _EMPTY
        if isinstance(expression, ast.Attribute):
            if expression.attr == "__dict__":
                return TypeShape(runtime_reasons=frozenset({"builtin-target"}))
            direct_id, _ = self.bindings.resolve_reference(
                module_name,
                class_qname,
                dotted(expression),
                scope_id,
            )
            direct_shape = self._shape_for_reference(direct_id)
            if direct_shape != _EMPTY:
                return direct_shape
            receiver = self.expression_shape(
                expression.value,
                module_name,
                class_qname,
                scope_id,
                before,
                seen,
            )
            result = _EMPTY
            method_targets: set[str] = set()
            for class_id in receiver.direct:
                class_name = self.facts.node_qnames.get(class_id)
                if class_name:
                    result = result.merge(self._field_shape(class_name, expression.attr, seen))
                method_targets.update(self._method_targets(class_id, expression.attr))
            if method_targets:
                result = result.merge(TypeShape(callables=frozenset(method_targets)))
            if result == _EMPTY and receiver.runtime_reasons:
                return TypeShape(runtime_reasons=receiver.runtime_reasons)
            return result
        if isinstance(expression, ast.Lambda):
            lambda_id = self.facts.lambda_ids.get((module_name, expression.lineno, expression.col_offset))
            return TypeShape(callables=frozenset({lambda_id})) if lambda_id else _EMPTY
        if isinstance(expression, ast.Subscript):
            container = self.expression_shape(
                expression.value,
                module_name,
                class_qname,
                scope_id,
                before,
                seen,
            )
            element = container.element_shape()
            if element != _EMPTY:
                return element
            return TypeShape(runtime_reasons=container.runtime_reasons)
        if isinstance(expression, ast.Call):
            reference = self._special_call(expression, module_name, class_qname, scope_id)
            if reference == "partial" and expression.args:
                target_shape = self.expression_shape(
                    expression.args[0],
                    module_name,
                    class_qname,
                    scope_id,
                    expression,
                    seen,
                )
                if target_shape.callables:
                    return TypeShape(callables=target_shape.callables)
            if reference == "getattr" and len(expression.args) >= 2:
                attribute_name = expression.args[1]
                if isinstance(attribute_name, ast.Constant) and isinstance(attribute_name.value, str):
                    receiver = self.expression_shape(
                        expression.args[0],
                        module_name,
                        class_qname,
                        scope_id,
                        expression,
                        seen,
                    )
                    result = _EMPTY
                    method_targets: set[str] = set()
                    for class_id in receiver.direct:
                        class_name = self.facts.node_qnames.get(class_id)
                        if class_name:
                            result = result.merge(
                                self._field_shape(class_name, attribute_name.value, seen)
                            )
                        method_targets.update(
                            self._method_targets(class_id, attribute_name.value)
                        )
                    if method_targets:
                        result = result.merge(
                            TypeShape(callables=frozenset(method_targets))
                        )
                    if result != _EMPTY:
                        return result
            if isinstance(expression.func, ast.Attribute) and expression.func.attr in _CONTAINER_ACCESSORS:
                element = self._accessor_shape(expression, module_name, class_qname, scope_id, seen)
                if element != _EMPTY:
                    return element
            targets, reason = self._callable_targets(
                expression.func,
                module_name,
                class_qname,
                scope_id,
                expression,
                seen,
            )
            result = _EMPTY
            for target_id in targets:
                kind = self._kind(target_id)
                if kind == "type":
                    result = result.merge(TypeShape(direct=frozenset({target_id})))
                elif kind in {"function", "method"}:
                    result = result.merge(self.function_return_shape(target_id))
            if result == _EMPTY and reason in {
                "builtin-target",
                "external-target",
                "dynamic-target",
            }:
                return TypeShape(runtime_reasons=frozenset({reason}))
            return result
        if isinstance(expression, ast.Constant):
            return TypeShape(runtime_reasons=frozenset({"builtin-target"}))
        if isinstance(expression, ast.JoinedStr):
            return TypeShape(runtime_reasons=frozenset({"builtin-target"}))
        if isinstance(expression, ast.BinOp):
            left = self.expression_shape(
                expression.left, module_name, class_qname, scope_id, before, seen
            )
            if isinstance(expression.op, ast.Div) and left != _EMPTY:
                return left
            return left.merge(
                self.expression_shape(
                    expression.right, module_name, class_qname, scope_id, before, seen
                )
            )
        if isinstance(expression, ast.UnaryOp):
            return self.expression_shape(
                expression.operand, module_name, class_qname, scope_id, before, seen
            )
        if isinstance(expression, (ast.Compare, ast.FormattedValue)):
            return TypeShape(runtime_reasons=frozenset({"builtin-target"}))
        if isinstance(expression, ast.IfExp):
            return self.expression_shape(expression.body, module_name, class_qname, scope_id, before, seen).merge(
                self.expression_shape(expression.orelse, module_name, class_qname, scope_id, before, seen)
            )
        if isinstance(expression, ast.BoolOp):
            return _merge_shapes(
                [
                    self.expression_shape(item, module_name, class_qname, scope_id, before, seen)
                    for item in expression.values
                ]
            )
        if isinstance(expression, ast.NamedExpr):
            return self.expression_shape(expression.value, module_name, class_qname, scope_id, before, seen)
        if isinstance(expression, ast.Await):
            return self.expression_shape(expression.value, module_name, class_qname, scope_id, before, seen)
        if isinstance(expression, (ast.List, ast.Set, ast.Tuple)):
            return _elements_from_shapes(
                [
                    self.expression_shape(item, module_name, class_qname, scope_id, before, seen)
                    for item in expression.elts
                ]
            )
        if isinstance(expression, ast.Dict):
            return _elements_from_shapes(
                [
                    self.expression_shape(item, module_name, class_qname, scope_id, before, seen)
                    for item in expression.values
                    if item is not None
                ]
            )
        if isinstance(expression, (ast.ListComp, ast.SetComp, ast.GeneratorExp)):
            return _elements_from_shapes(
                [self.expression_shape(expression.elt, module_name, class_qname, scope_id, expression, seen)]
            )
        if isinstance(expression, ast.DictComp):
            return _elements_from_shapes(
                [self.expression_shape(expression.value, module_name, class_qname, scope_id, expression, seen)]
            )
        return _EMPTY
