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
			identity := "type:" + importPath + ":" + typeSpec.Name.Name
			scanner.add("type", identity, typeSpec.Name.Name, owner,
				sourceSpan(scanner.set, typeSpec.Pos(), typeSpec.End()),
				containerMetadata(pkgIdentity))
			if interfaceType, ok := typeSpec.Type.(*ast.InterfaceType); ok {
				scanner.addInterfaceMethods(owner, importPath, identity, typeSpec.Name.Name, interfaceType)
			}
			if structType, ok := typeSpec.Type.(*ast.StructType); ok {
				scanner.addStructFields(owner, importPath, identity, typeSpec.Name.Name, structType)
			}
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

func (scanner *structuralScanner) addStructFields(
	owner, importPath, container, _ string,
	structType *ast.StructType,
) {
	if structType.Fields == nil {
		return
	}
	for _, field := range structType.Fields.List {
		declaredType := scanner.expressionText(field.Type)
		names := field.Names
		if len(names) == 0 {
			names = []*ast.Ident{ast.NewIdent(embeddedFieldName(field.Type))}
		}
		for _, name := range names {
			pos := name.Pos()
			if !pos.IsValid() {
				pos = field.Pos()
			}
			position := scanner.set.PositionFor(pos, false)
			identity := fmt.Sprintf("field:%s:%s:%d:%d:%s",
				importPath, owner, position.Line, position.Column, name.Name)
			metadata := containerMetadata(container)
			declaration, err := json.Marshal(declarationFacts{
				Visibility:   exportVisibility(name.Name),
				DeclaredType: declaredType,
			})
			if err == nil {
				metadata["declaration"] = string(declaration)
			}
			spanEnd := name.End()
			if !name.Pos().IsValid() {
				spanEnd = field.End()
			}
			scanner.add("field",
				identity,
				name.Name, owner,
				sourceSpan(scanner.set, pos, spanEnd),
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

func embeddedFieldName(expression ast.Expr) string {
	name := expressionName(expression)
	name = strings.TrimPrefix(name, "*")
	if index := strings.LastIndex(name, "."); index >= 0 {
		return name[index+1:]
	}
	return name
}

func exportVisibility(name string) string {
	if ast.IsExported(name) {
		return "public"
	}
	return "private"
}

func (scanner *structuralScanner) addInterfaceMethods(
	owner, importPath, container, interfaceName string,
	interfaceType *ast.InterfaceType,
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
			scanner.add("method",
				interfaceMethodIdentity(importPath, interfaceName, name.Name),
				name.Name, owner,
				sourceSpan(scanner.set, field.Pos(), field.End()),
				containerMetadata(container))
		}
	}
}

func (scanner *structuralScanner) collectBodyDeclarations(
	owner, importPath, parent string,
	body *ast.BlockStmt,
) {
	ast.Inspect(body, func(node ast.Node) bool {
		if spec, ok := node.(*ast.TypeSpec); ok {
			position := scanner.set.PositionFor(spec.Name.Pos(), false)
			identity := localTypeIdentity(importPath, owner, spec.Name.Name, position)
			scanner.add("type", identity, spec.Name.Name, owner,
				sourceSpan(scanner.set, spec.Pos(), spec.End()), containerMetadata(parent))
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
