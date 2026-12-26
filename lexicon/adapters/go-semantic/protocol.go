package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"path"
	"path/filepath"
	"strings"
)

const protocolVersion uint32 = 3

type request struct {
	ProtocolVersion uint32    `json:"protocol_version"`
	RepositoryRoot  string    `json:"repository_root"`
	Files           []string  `json:"files"`
	IgnoredGoFiles  []string  `json:"ignored_go_files,omitempty"`
	Modules         []module  `json:"modules,omitempty"`
	Execution       execution `json:"execution"`
}

type module struct {
	Root string `json:"root"`
	Path string `json:"path"`
}

type execution struct {
	Workers    int `json:"workers"`
	Shards     int `json:"shards"`
	MergeFanIn int `json:"merge_fan_in"`
}

type response struct {
	ProtocolVersion uint32        `json:"protocol_version"`
	Observations    []observation `json:"observations"`
}

func decodeRequest(data []byte) (request, error) {
	var value request
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(&value); err != nil {
		return request{}, err
	}
	if err := decoder.Decode(&struct{}{}); err != io.EOF {
		if err == nil {
			return request{}, fmt.Errorf("multiple JSON values")
		}
		return request{}, err
	}
	if err := validateRequest(value); err != nil {
		return request{}, err
	}
	return value, nil
}

func validateRequest(value request) error {
	if value.ProtocolVersion != protocolVersion {
		return fmt.Errorf("unsupported Go semantic protocol version %d", value.ProtocolVersion)
	}
	if !filepath.IsAbs(value.RepositoryRoot) || filepath.Clean(value.RepositoryRoot) != value.RepositoryRoot {
		return fmt.Errorf("repository_root must be an absolute cleaned path")
	}
	if err := validateInputPaths("files", value.Files, true); err != nil {
		return err
	}
	if err := validateInputPaths("ignored_go_files", value.IgnoredGoFiles, false); err != nil {
		return err
	}
	for index, module := range value.Modules {
		if module.Root != "." {
			if err := validateOwner(module.Root); err != nil {
				return fmt.Errorf("modules[%d].root: %w", index, err)
			}
		}
		if strings.TrimSpace(module.Path) == "" {
			return fmt.Errorf("modules[%d].path is empty", index)
		}
	}
	if value.Execution.Workers < 1 || value.Execution.Shards < 1 || value.Execution.MergeFanIn < 2 {
		return fmt.Errorf("invalid semantic execution parameters")
	}
	return nil
}

func validateInputPaths(field string, files []string, allowManifest bool) error {
	for index, file := range files {
		if err := validateOwner(file); err != nil {
			return fmt.Errorf("%s[%d]: %w", field, index, err)
		}
		if path.Ext(file) != ".go" && !(allowManifest && path.Base(file) == "go.mod") {
			return fmt.Errorf("%s[%d]: unsupported semantic input %q", field, index, file)
		}
	}
	return nil
}

func validateOwner(owner string) error {
	if owner == "" || strings.Contains(owner, "\\") || strings.HasPrefix(owner, "/") {
		return fmt.Errorf("owner path %q is not repository-relative canonical form", owner)
	}
	cleaned := path.Clean(owner)
	if cleaned != owner || cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return fmt.Errorf("owner path %q is not repository-relative canonical form", owner)
	}
	return nil
}
