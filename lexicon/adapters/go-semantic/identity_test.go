package main

import (
	"go/ast"
	"testing"
)

func TestDeclarationIdentityAppliesGoTestNamingRule(t *testing.T) {
	cases := []struct {
		name     string
		kind     string
		identity string
	}{
		{"Test", "test", "test:example.com/math:Test"},
		{"TestPlus", "test", "test:example.com/math:TestPlus"},
		{"Test_underscore", "test", "test:example.com/math:Test_underscore"},
		{"Test1", "test", "test:example.com/math:Test1"},
		{"TestΔ", "test", "test:example.com/math:TestΔ"},
		{"TestÉ", "test", "test:example.com/math:TestÉ"},
		{"Testhelper", "function", "function:example.com/math:Testhelper"},
		{"Testé", "function", "function:example.com/math:Testé"},
		{"Testδ", "function", "function:example.com/math:Testδ"},
		{"ExamplePlus", "function", "function:example.com/math:ExamplePlus"},
		{"BenchmarkPlus", "function", "function:example.com/math:BenchmarkPlus"},
	}
	for _, test := range cases {
		declaration := &ast.FuncDecl{Name: ast.NewIdent(test.name)}
		kind, identity := declarationIdentity("example.com/math", "math_test.go", declaration)
		if kind != test.kind || identity != test.identity {
			t.Errorf("%s: got (%q, %q), want (%q, %q)",
				test.name, kind, identity, test.kind, test.identity)
		}
	}

	declaration := &ast.FuncDecl{Name: ast.NewIdent("Testhelper")}
	kind, identity := declarationIdentity("example.com/math", "math.go", declaration)
	if kind != "function" || identity != "function:example.com/math:Testhelper" {
		t.Errorf("non-test file: got (%q, %q)", kind, identity)
	}
}
