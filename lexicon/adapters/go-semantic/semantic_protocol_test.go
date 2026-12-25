package main

import (
	"os"
	"path/filepath"
	"testing"
)

func scanSemanticProtocol(t *testing.T, files map[string]string) []semanticFileObservation {
	t.Helper()
	root := t.TempDir()
	names := []string{"go.mod"}
	if err := os.WriteFile(
		filepath.Join(root, "go.mod"),
		[]byte("module example.com/semantic\n\ngo 1.22\n"),
		0o644,
	); err != nil {
		t.Fatal(err)
	}
	for name, source := range files {
		absolute := filepath.Join(root, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(absolute), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(absolute, []byte(source), 0o644); err != nil {
			t.Fatal(err)
		}
		names = append(names, name)
	}
	result, err := scanStructural(request{
		ProtocolVersion: protocolVersion,
		RepositoryRoot:  root,
		Files:           names,
		Modules:         []module{{Root: ".", Path: "example.com/semantic"}},
		Execution:       execution{Workers: 1, Shards: 1, MergeFanIn: 2},
	})
	if err != nil {
		t.Fatal(err)
	}
	var observations []semanticFileObservation
	for _, value := range result.Observations {
		if semantic, ok := value.(semanticFileObservation); ok {
			observations = append(observations, semantic)
		}
	}
	return observations
}

func semanticFileFor(
	t *testing.T,
	observations []semanticFileObservation,
	owner string,
) semanticFileObservation {
	t.Helper()
	for _, value := range observations {
		if value.Owner == owner {
			return value
		}
	}
	t.Fatalf("no semantic-file observation for %s in %#v", owner, observations)
	return semanticFileObservation{}
}

func actionKinds(handler semanticErrorHandler) map[string]bool {
	kinds := make(map[string]bool)
	for _, action := range handler.Actions {
		kinds[action.Kind] = true
	}
	return kinds
}

func flowKinds(handler semanticErrorHandler) map[string]bool {
	kinds := make(map[string]bool)
	for _, flow := range handler.Flows {
		kinds[flow.Kind] = true
	}
	return kinds
}

func TestSemanticFileEmitsErrorHandlerEvidence(t *testing.T) {
	files := map[string]string{
		"main.go": `package semantic

import "log/slog"

func open() error { return nil }

func propagate() error {
	if err := open(); err != nil {
		return err
	}
	return nil
}

func record() error {
	if err := open(); err != nil {
		slog.Error("open failed", "err", err)
		return nil
	}
	return nil
}

func recoverOut() {
	defer func() {
		if r := recover(); r != nil {
			println("recovered")
		}
	}()
}
`,
	}
	observations := scanSemanticProtocol(t, files)
	file := semanticFileFor(t, observations, "main.go")
	if file.Generated {
		t.Fatal("main.go marked generated")
	}
	if len(file.Handlers) != 3 {
		t.Fatalf("handlers = %#v, want 3", file.Handlers)
	}
	actions := make(map[string]bool)
	for _, handler := range file.Handlers {
		for kind := range actionKinds(handler) {
			actions[kind] = true
		}
	}
	for _, want := range []string{"propagate", "record", "recover"} {
		if !actions[want] {
			t.Fatalf("actions = %#v, want %s", actions, want)
		}
	}
}

func TestSemanticFileFlagsSwallowedAndSuppressedHandlers(t *testing.T) {
	files := map[string]string{
		"main.go": `package semantic

func open() error { return nil }

func swallowed() {
	if err := open(); err != nil {
	}
	println("continuing")
}

func suppressed() {
	if err := open(); err != nil {
		// intentionally ignored
	}
}
`,
	}
	observations := scanSemanticProtocol(t, files)
	file := semanticFileFor(t, observations, "main.go")
	if len(file.Handlers) != 2 {
		t.Fatalf("handlers = %#v, want 2", file.Handlers)
	}
	flows := make(map[string]bool)
	for _, handler := range file.Handlers {
		if len(handler.Actions) != 0 {
			t.Fatalf("empty handler actions = %#v", handler.Actions)
		}
		for kind := range flowKinds(handler) {
			flows[kind] = true
		}
	}
	for _, want := range []string{"continuation", "intentional-suppression"} {
		if !flows[want] {
			t.Fatalf("flows = %#v, want %s", flows, want)
		}
	}
}

func TestSemanticFileEmitsFallibleOutcomesWithConsumeSpans(t *testing.T) {
	files := map[string]string{
		"main.go": `package semantic

func open() error { return nil }

func unchecked() {
	open()
}

func blanked() {
	_ = open()
}

func checked() error {
	if err := open(); err != nil {
		return err
	}
	return nil
}

func returned() error {
	return open()
}
`,
	}
	observations := scanSemanticProtocol(t, files)
	file := semanticFileFor(t, observations, "main.go")
	if len(file.Outcomes) != 4 {
		t.Fatalf("outcomes = %#v, want 4", file.Outcomes)
	}
	var unchecked, blanked, checked, returned *semanticOutcomeOperation
	for index := range file.Outcomes {
		outcome := &file.Outcomes[index]
		if outcome.Obligation != "fallible" {
			t.Fatalf("obligation = %#v", outcome)
		}
		switch outcome.Span.StartLine {
		case 6:
			unchecked = outcome
		case 10:
			blanked = outcome
		case 14:
			checked = outcome
		case 21:
			returned = outcome
		}
	}
	if unchecked == nil || blanked == nil || checked == nil || returned == nil {
		t.Fatalf("outcome spans = %#v", file.Outcomes)
	}
	if unchecked.ConsumeSpan != nil {
		t.Fatalf("unchecked consume = %#v", unchecked.ConsumeSpan)
	}
	if blanked.ConsumeSpan != nil {
		t.Fatalf("blanked consume = %#v", blanked.ConsumeSpan)
	}
	if checked.ConsumeSpan == nil {
		t.Fatal("checked outcome should be consumed")
	}
	if returned.ConsumeSpan == nil {
		t.Fatal("returned outcome should be consumed")
	}
}

func TestSemanticFileSuppressesGeneratedSources(t *testing.T) {
	files := map[string]string{
		"gen.go": `// Code generated by fixture. DO NOT EDIT.

package semantic

func generated() error {
	if err := missing(); err != nil {
	}
	return nil
}
`,
	}
	observations := scanSemanticProtocol(t, files)
	file := semanticFileFor(t, observations, "gen.go")
	if !file.Generated {
		t.Fatal("gen.go should be marked generated")
	}
	if len(file.Handlers) != 0 || len(file.Outcomes) != 0 {
		t.Fatalf("generated evidence = %#v", file)
	}
}
