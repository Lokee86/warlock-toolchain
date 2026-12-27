package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"go/ast"
	"go/printer"
	"strings"
)

type parameterFact struct {
	Name         string `json:"name"`
	DeclaredType string `json:"declared_type,omitempty"`
	Mode         string `json:"mode,omitempty"`
}

type declarationFacts struct {
	Visibility   string          `json:"visibility,omitempty"`
	DeclaredType string          `json:"declared_type,omitempty"`
	ReturnType   string          `json:"return_type,omitempty"`
	Parameters   []parameterFact `json:"parameters,omitempty"`
}

func (scanner *structuralScanner) addDeclaration(
	owner, importPath, pkgIdentity string,
	value ast.Decl,
) {
	switch value := value.(type) {
	case *ast.GenDecl:
		for _, specification := range value.Specs {
			typeSpec, ok := specification.(*ast.TypeSpec)
			if !ok {
				continue
			}
			scanner.addType(owner, importPath, pkgIdentity, typeSpec, false)
		}
	case *ast.FuncDecl:
		kind, identity := declarationIdentity(importPath, owner, value)
		scanner.add(kind, identity, value.Name.Name, owner,
			sourceSpan(scanner.set, value.Pos(), value.End()),
			scanner.functionMetadata(pkgIdentity, value))
		if value.Body != nil {
			scanner.collectBodyDeclarations(owner, importPath, identity, value.Body)
		}
	}
}

func (scanner *structuralScanner) addType(owner, importPath, parent string, spec *ast.TypeSpec, local bool) {
	receiver := spec.Name.Name
	if local {
		receiver = localTypeName(owner, receiver, scanner.set.PositionFor(spec.Name.Pos(), false))
	}
	identity := "type:" + importPath + ":" + receiver
	scanner.add("type", identity, spec.Name.Name, owner,
		sourceSpan(scanner.set, spec.Pos(), spec.End()), typeMetadata(parent, local))
	switch body := spec.Type.(type) {
	case *ast.InterfaceType:
		scanner.addInterfaceMethods(owner, importPath, identity, receiver, body, local)
	case *ast.StructType:
		scanner.addStructFields(owner, importPath, identity, body, local)
	}
}

func typeMetadata(parent string, local bool) map[string]string {
	metadata := containerMetadata(parent)
	if local {
		metadata["local"] = "true"
	}
	return metadata
}

func (scanner *structuralScanner) addStructFields(
	owner, importPath, container string,
	structType *ast.StructType, local bool,
) {
	if structType.Fields == nil {
		return
	}
	for _, field := range structType.Fields.List {
		declaredType := scanner.expressionText(field.Type)
		names := field.Names
		if len(names) == 0 {
			name := embeddedFieldIdent(field.Type)
			if name == nil {
				continue
			}
			names = []*ast.Ident{name}
		}
		for _, name := range names {
			position := scanner.set.PositionFor(name.Pos(), false)
			identity := fmt.Sprintf("field:%s:%s:%d:%d:%s",
				importPath, owner, position.Line, position.Column, name.Name)
			metadata := typeMetadata(container, local)
			declaration, err := json.Marshal(declarationFacts{
				Visibility:   exportVisibility(name.Name),
				DeclaredType: declaredType,
			})
			if err == nil {
				metadata["declaration"] = string(declaration)
			}
			scanner.add("field",
				identity,
				name.Name, owner,
				sourceSpan(scanner.set, name.Pos(), name.End()),
				metadata)
		}
	}
}

func (scanner *structuralScanner) functionMetadata(
	pkgIdentity string,
	declaration *ast.FuncDecl,
) map[string]string {
	metadata := containerMetadata(pkgIdentity)
	facts := declarationFacts{
		Visibility: exportVisibility(declaration.Name.Name),
	}
	if declaration.Recv != nil && len(declaration.Recv.List) > 0 {
		receiver := declaration.Recv.List[0]
		name := ""
		if len(receiver.Names) > 0 {
			name = receiver.Names[0].Name
		}
		facts.Parameters = append(facts.Parameters, parameterFact{
			Name:         name,
			DeclaredType: scanner.expressionText(receiver.Type),
			Mode:         "self",
		})
	}
	facts.Parameters = append(facts.Parameters, scanner.fieldListParameters(declaration.Type.Params)...)
	facts.ReturnType = scanner.resultsType(declaration.Type.Results)
	if encoded, err := json.Marshal(facts); err == nil {
		metadata["declaration"] = string(encoded)
	}
	return metadata
}

func (scanner *structuralScanner) fieldListParameters(list *ast.FieldList) []parameterFact {
	if list == nil {
		return nil
	}
	var parameters []parameterFact
	for _, field := range list.List {
		declaredType := scanner.expressionText(field.Type)
		if len(field.Names) == 0 {
			parameters = append(parameters, parameterFact{DeclaredType: declaredType})
			continue
		}
		for _, name := range field.Names {
			parameters = append(parameters, parameterFact{
				Name:         name.Name,
				DeclaredType: declaredType,
			})
		}
	}
	return parameters
}

func (scanner *structuralScanner) resultsType(list *ast.FieldList) string {
	if list == nil || len(list.List) == 0 {
		return ""
	}
	var types []string
	for _, field := range list.List {
		declaredType := scanner.expressionText(field.Type)
		count := len(field.Names)
		if count == 0 {
			count = 1
		}
		for range count {
			types = append(types, declaredType)
		}
	}
	if len(types) == 1 {
		return types[0]
	}
	return "(" + strings.Join(types, ", ") + ")"
}

func (scanner *structuralScanner) expressionText(expression ast.Expr) string {
	var buffer bytes.Buffer
	if err := printer.Fprint(&buffer, scanner.set, expression); err != nil {
		return fmt.Sprintf("%T", expression)
	}
	return buffer.String()
}

// Go keys embedded fields at the type identifier, even in *pkg.T[A, B].
func embeddedFieldIdent(expression ast.Expr) *ast.Ident {
	switch e := ast.Unparen(expression).(type) {
	case *ast.Ident:
		return e
	case *ast.SelectorExpr:
		return e.Sel
	case *ast.StarExpr:
		return embeddedFieldIdent(e.X)
	case *ast.IndexExpr:
		return embeddedFieldIdent(e.X)
	case *ast.IndexListExpr:
		return embeddedFieldIdent(e.X)
	}
	return nil
}

func exportVisibility(name string) string {
	if ast.IsExported(name) {
		return "public"
	}
	return "private"
}

func (scanner *structuralScanner) addInterfaceMethods(
	owner, importPath, container, interfaceName string,
	interfaceType *ast.InterfaceType, local bool,
) {
	if interfaceType.Methods == nil {
		return
	}
	for _, field := range interfaceType.Methods.List {
		if len(field.Names) == 0 {
			continue
		}
		if _, ok := field.Type.(*ast.FuncType); !ok {
			continue
		}
		for _, name := range field.Names {
			identity := interfaceMethodIdentity(importPath, interfaceName, name.Name)
			if local {
				pos := scanner.set.PositionFor(name.Pos(), false)
				scanner.localMethods[methodPosition{owner, pos.Offset}] = identity
			}
			scanner.add("method", identity, name.Name, owner,
				sourceSpan(scanner.set, field.Pos(), field.End()), typeMetadata(container, local))
		}
	}
}

func (scanner *structuralScanner) collectBodyDeclarations(
	owner, importPath, parent string,
	body *ast.BlockStmt,
) {
	ast.Inspect(body, func(node ast.Node) bool {
		if spec, ok := node.(*ast.TypeSpec); ok {
			scanner.addType(owner, importPath, parent, spec, true)
			return true
		}
		literal, ok := node.(*ast.FuncLit)
		if !ok {
			return true
		}
		position := scanner.set.PositionFor(literal.Pos(), false)
		identity := closureIdentity(importPath, owner, position)
		if scanner.closures == nil {
			scanner.closures = make(map[string]bool)
		}
		scanner.closures[identity] = true
		scanner.add(
			"function",
			identity,
			fmt.Sprintf("closure@%d:%d", position.Line, position.Column),
			owner,
			sourceSpan(scanner.set, literal.Pos(), literal.End()),
			containerMetadata(parent),
		)
		scanner.collectBodyDeclarations(owner, importPath, identity, literal.Body)
		return false
	})
}

func containerMetadata(identity string) map[string]string {
	return map[string]string{"container": identity}
}
