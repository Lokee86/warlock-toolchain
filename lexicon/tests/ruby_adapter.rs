mod support;

use lexicon::{AdapterHost, AdapterRequest, FactRecord, NodeRecord};
use std::{collections::BTreeMap, path::Path};
use support::{TestDirectory, scan_adapter::write};

fn repository(files: &[(&str, &str)]) -> TestDirectory {
    let root = TestDirectory::new("ruby");
    for (name, contents) in files {
        write(&root.path, name, contents);
    }
    root
}

fn analyze_root(root: &Path) -> Vec<FactRecord> {
    AdapterHost::new("adapters")
        .analyze(&AdapterRequest {
            language: "ruby".into(),
            repository: root.to_path_buf(),
            ..Default::default()
        })
        .unwrap()
        .records
}

fn analyze(files: &[(&str, &str)]) -> Vec<FactRecord> {
    let root = repository(files);
    analyze_root(&root.path)
}

fn nodes(records: &[FactRecord]) -> BTreeMap<String, NodeRecord> {
    records
        .iter()
        .filter_map(|r| match r {
            FactRecord::Node(n) => Some((n.id.clone(), n.clone())),
            _ => None,
        })
        .collect()
}

fn id_for(nodes: &BTreeMap<String, NodeRecord>, qualified: &str) -> String {
    nodes
        .values()
        .find(|n| n.qualified_name == qualified)
        .unwrap_or_else(|| panic!("missing node {qualified}"))
        .id
        .clone()
}

fn call_targets(
    records: &[FactRecord],
    nodes: &BTreeMap<String, NodeRecord>,
    source: &str,
    relation: &str,
) -> Vec<String> {
    records
        .iter()
        .filter_map(|r| match r {
            FactRecord::Edge(e) if e.source == source && e.relation == relation => {
                nodes.get(&e.target).map(|n| n.qualified_name.clone())
            }
            _ => None,
        })
        .collect()
}

fn assert_call(
    records: &[FactRecord],
    nodes: &BTreeMap<String, NodeRecord>,
    source: &str,
    target: &str,
) {
    let source_id = id_for(nodes, source);
    assert!(
        call_targets(records, nodes, &source_id, "calls")
            .iter()
            .any(|q| q == target),
        "missing call {source} -> {target}\n{records:#?}"
    );
}

#[test]
fn extracts_declarations_imports_and_inheritance() {
    let records = analyze(&[
        (
            "lib/sample.rb",
            r#"require "json"
require(name)
module Outer
  VERSION = 1
  module Inner
    class Child < Base
      def run
      end
    end
  end
end
"#,
        ),
        ("lib/base.rb", "class Base; end\n"),
        ("vendor/ignored.rb", "class Ignored; end\n"),
        (".git/ignored.rb", "class IgnoredGit; end\n"),
    ]);
    let nodes = nodes(&records);
    for qualified in [
        "Outer",
        "Outer::VERSION",
        "Outer::Inner",
        "Outer::Inner::Child",
        "Outer::Inner::Child#run",
    ] {
        assert!(
            nodes.values().any(|n| n.qualified_name == qualified),
            "{qualified}"
        );
    }
    assert!(nodes.values().any(
        |n| n.kind == "import" && n.attributes.as_ref().is_some_and(|a| a["target"] == "json")
    ));
    for relation in ["contains", "defines", "imports", "extends"] {
        assert!(
            records
                .iter()
                .any(|r| matches!(r, FactRecord::Edge(e) if e.relation == relation))
        );
    }
    assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.relation == "imports" && u.reason == "dynamic-target")));
    assert!(
        !nodes
            .values()
            .any(|n| n.path.contains("vendor") || n.path.contains(".git"))
    );
}

#[test]
fn restarted_fixture_sequence_preserves_existing_repository() {
    use std::sync::atomic::AtomicU64;

    // A restarted process may reuse the same PID and start its counter at zero.
    let start = || TestDirectory::with_sequence("ruby-restart", &AtomicU64::new(0));
    let previous = start();
    write(&previous.path, "old.rb", "class Old; end\n");

    let current = start();
    assert_ne!(current.path, previous.path);
    assert!(!current.path.join("old.rb").exists());
    drop(current);
    assert!(previous.path.join("old.rb").is_file());
}

#[test]
fn ids_and_output_are_deterministic() {
    let root = repository(&[
        ("lib/a.rb", "module A\n def x; end\nend\n"),
        ("lib/b.rb", "class B < A\nend\n"),
    ]);
    let first = analyze_root(&root.path);
    let second = analyze_root(&root.path);
    assert_eq!(first, second);
    let mut ids = first
        .iter()
        .filter_map(|r| match r {
            FactRecord::Node(n) => Some(n.id.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let original_len = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), original_len);
    assert!(
        ids.iter()
            .all(|id| id.starts_with("sha256:") && id.len() == 71)
    );
}

#[test]
fn emits_gemfile_gemspec_and_require_relative_dependencies() {
    let records = analyze(&[
        (
            "Gemfile",
            "source \"https://rubygems.org\"\ngem \"rails\", \"~> 7.0\"\ngem 'sidekiq', '~> 7'\n# gem \"commented\", \"~> 1\"\ngroup :development do\n gem \"rubocop\", \">= 1\"\nend\ngroup :test do\n gem 'minitest', \"~> 5\"\nend\n",
        ),
        (
            "demo.gemspec",
            "spec.add_dependency \"json\", \">= 2\"\nspec.add_runtime_dependency \"oj\", \">= 3\"\nspec.add_development_dependency \"rspec\", \"~> 3\"\nspec.add_development_dependency 'simplecov'\n",
        ),
        ("lib/main.rb", "require_relative \"support\"\n"),
        ("lib/support.rb", "VALUE = 1\n"),
        ("dynamic.rb", "require(name)\n"),
    ]);
    let deps = records
        .iter()
        .filter_map(|r| match r {
            FactRecord::Edge(e) if e.relation == "depends-on" => Some(e),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(deps.iter().any(|e| {
        e.attributes
            .as_ref()
            .is_some_and(|a| a["constraint"] == "~> 7.0")
    }));
    assert!(deps.iter().any(|e| {
        e.attributes
            .as_ref()
            .is_some_and(|a| a["category"] == "development" && a["dev"] == true)
    }));
    assert!(deps.iter().any(|e| {
        e.target == lexicon::node_id("ruby", "module", "dependency:ruby:sidekiq")
            && e.attributes
                .as_ref()
                .is_some_and(|a| a["category"] == "runtime" && a["constraint"] == "~> 7")
    }));
    assert!(deps.iter().any(|e| {
        e.target == lexicon::node_id("ruby", "module", "dependency:ruby:minitest")
            && e.attributes
                .as_ref()
                .is_some_and(|a| a["category"] == "test" && a["dev"] == true)
    }));
    assert!(deps.iter().any(|e| {
        e.target == lexicon::node_id("ruby", "module", "dependency:ruby:oj")
            && e.attributes
                .as_ref()
                .is_some_and(|a| a["category"] == "runtime")
    }));
    assert!(deps.iter().any(|e| {
        e.target == lexicon::node_id("ruby", "module", "dependency:ruby:simplecov")
            && e.attributes
                .as_ref()
                .is_some_and(|a| a["category"] == "development" && a["dev"] == true)
    }));
    assert!(
        deps.iter().all(|e| {
            e.target != lexicon::node_id("ruby", "module", "dependency:ruby:commented")
        })
    );
    assert!(deps.iter().any(|e| {
        e.attributes
            .as_ref()
            .is_some_and(|a| a["category"] == "local" && a["path"] == "lib/support.rb")
    }));
    assert!(
        !nodes(&records)
            .values()
            .any(|n| n.qualified_name == "dependency:ruby:name")
    );
}

#[test]
fn preserves_callsites_blocks_and_ambiguity() {
    let records = analyze(&[(
        "local.rb",
        r#"class Local
  register :external_dsl

  def run
    helper
    unique(1)
    missing
    explicit.helper
    send(:helper)
    records.each do |record|
      helper
    end
    helper do
      helper
    end
  end

  def helper; end
  def unique(value); value; end
  def ambiguous; end
  def ambiguous; end
  def use_ambiguous
    ambiguous
  end
end
"#,
    )]);
    let nodes = nodes(&records);
    let run = id_for(&nodes, "Local#run");
    let direct = call_targets(&records, &nodes, &run, "calls");
    assert!(direct.iter().filter(|q| *q == "Local#helper").count() >= 2);
    assert!(direct.iter().any(|q| q == "Local#unique"));

    let block_ids = nodes
        .values()
        .filter(|n| {
            n.kind == "function" && n.attributes.as_ref().is_some_and(|a| a["block"] == true)
        })
        .map(|n| n.id.clone())
        .collect::<Vec<_>>();
    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if block_ids.contains(&e.source)
        && nodes.get(&e.target).is_some_and(|n| n.qualified_name == "Local#helper"))));

    let unresolved = records
        .iter()
        .filter_map(|r| match r {
            FactRecord::Unresolved(u) => Some(u),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        unresolved
            .iter()
            .any(|u| u.expression == "missing" && u.reason == "missing-target")
    );
    assert!(
        unresolved
            .iter()
            .any(|u| u.expression == "explicit.helper" && u.reason == "dynamic-target")
    );
    assert!(
        unresolved
            .iter()
            .any(|u| u.relation == "defines" && u.expression.starts_with("send"))
    );
    let ambiguous_source = id_for(&nodes, "Local#use_ambiguous");
    assert!(
        call_targets(&records, &nodes, &ambiguous_source, "calls")
            .iter()
            .any(|q| q == "Local#ambiguous")
    );
    assert!(
        !unresolved
            .iter()
            .any(|u| u.source == ambiguous_source && u.reason == "ambiguous-target")
    );
}

#[test]
fn classifies_runtime_dispatch_without_false_static_ambiguity() {
    let records = analyze(&[(
        "runtime_dispatch.rb",
        r#"module FrameworkConcern
  def request_context
    request
    controller_path
  end
end

class HarnessOne
  include FrameworkConcern
  def request; end
  def controller_path; end
end

class HarnessTwo
  include FrameworkConcern
  def request; end
  def controller_path; end
end

class Around
  def call
    yield
  end
end

Around.new.call { :first }
Around.new.call { :second }

class Injected
  def initialize(clock)
    @clock = clock
  end

  def run
    @clock.call
  end
end

Injected.new(-> { 1 }).run
Injected.new(-> { 2 }).run
"#,
    )]);
    let nodes = nodes(&records);
    let concern = id_for(&nodes, "FrameworkConcern#request_context");
    for expr in ["request", "controller_path"] {
        assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if u.source == concern && u.expression == expr && u.reason == "external-target")));
    }
    assert!(!records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.source == concern && e.relation == "possible-calls")));

    let around = id_for(&nodes, "Around#call");
    let injected = id_for(&nodes, "Injected#run");
    for id in [&around, &injected] {
        assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if &u.source == id && u.reason == "dynamic-target")));
        assert!(
            !records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if &u.source == id && u.reason == "ambiguous-target"))
        );
    }
}

#[test]
fn excludes_complete_warlock_state_directory_set() {
    let dirs = [
        ".ddocs",
        ".lexicon",
        ".arcana",
        ".grimoire",
        ".pitlord",
        ".cantrip",
        ".homunculus",
        ".incubus",
        ".ritual",
        ".warlock",
    ];
    let files = dirs
        .iter()
        .map(|d| {
            (
                format!("{d}/ignored.rb"),
                "class IgnoredState; end\n".to_string(),
            )
        })
        .collect::<Vec<_>>();
    let refs = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect::<Vec<_>>();
    let records = analyze(&refs);
    let nodes = nodes(&records);
    for dir in dirs {
        assert!(
            !nodes
                .values()
                .any(|n| n.path == format!("{dir}/ignored.rb"))
        );
    }
}

#[test]
fn resolves_ruby_static_call_semantics() {
    let records = analyze(&[(
        "semantic.rb",
        r#"module Support
  def support_call
    base_helper
  end
end

module Installed
  def installed_call; end
end

class Framework; end
Framework.include(Installed)

class Base
  include Support
  def base_helper; end
  def inherited; end
end

class Product
  def initialize; end
  def work; end
end

module Factory
  module_function
  def build
    Product.new
  end
end

class SingletonFactory
  class << self
    def build
      Product.new
    end
  end
end

Result = Struct.new(:value) do
  def success?
    value
  end
end

class Child < Base
  def run
    support_call
    inherited
    Factory.build.work
    SingletonFactory.build.work
    result = Result.new(value: Product.new)
    result.success?
    around { base_helper }
  end

  def around
    yield
  end
end

class InstalledChild < Framework
  def run
    installed_call
  end
end

class Parent
  def execute; end
end

class SuperChild < Parent
  def execute
    super
  end
end

class Alpha
  def execute; end
end

class Beta
  def execute; end
end

def dispatch(value)
  value.execute
end

dispatch(Alpha.new)
dispatch(Beta.new)
"#,
    )]);
    let nodes = nodes(&records);
    for (source, target) in [
        ("Child#run", "Support#support_call"),
        ("Child#run", "Base#inherited"),
        ("Support#support_call", "Base#base_helper"),
        ("Child#run", "Factory.build"),
        ("Child#run", "SingletonFactory.build"),
        ("Child#run", "Result#success?"),
        ("Result#success?", "Result#value"),
        ("InstalledChild#run", "Installed#installed_call"),
        ("SuperChild#execute", "Parent#execute"),
    ] {
        assert_call(&records, &nodes, source, target);
    }
    let child = id_for(&nodes, "Child#run");
    assert!(
        call_targets(&records, &nodes, &child, "calls")
            .iter()
            .filter(|q| *q == "Product#work")
            .count()
            >= 2
    );

    let super_child = id_for(&nodes, "SuperChild#execute");
    let parent = id_for(&nodes, "Parent#execute");
    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.source == super_child && e.target == parent && e.relation == "overrides")));

    let dispatch = id_for(&nodes, "dispatch");
    let mut possible = call_targets(&records, &nodes, &dispatch, "possible-calls");
    possible.sort();
    possible.dedup();
    assert_eq!(possible, vec!["Alpha#execute", "Beta#execute"]);
}

#[test]
fn emits_conservative_dataflow_for_reads_writes_compound_members_and_shadowing() {
    let records = analyze(&[(
        "dataflow.rb",
        r#"class Box
  VERSION = 3
  def run(value)
    @field = value
    local = value
    local += VERSION
    local += 1
    @field = local
    return local + value
  end
  def inner(value)
    local = value
    local
  end
end
"#,
    )]);
    let nodes = nodes(&records);
    let run = id_for(&nodes, "Box#run");
    let inner = id_for(&nodes, "Box#inner");
    let flow = records
        .iter()
        .filter_map(|r| match r {
            FactRecord::Edge(e) if e.relation == "reads" || e.relation == "writes" => Some(e),
            _ => None,
        })
        .collect::<Vec<_>>();

    let run_targets = flow
        .iter()
        .filter(|e| e.source == run)
        .filter_map(|e| nodes.get(&e.target))
        .collect::<Vec<_>>();
    let inner_targets = flow
        .iter()
        .filter(|e| e.source == inner)
        .filter_map(|e| nodes.get(&e.target))
        .collect::<Vec<_>>();
    assert!(
        run_targets
            .iter()
            .any(|n| n.name == "local" && n.kind == "variable")
    );
    assert!(
        run_targets
            .iter()
            .any(|n| n.name == "VERSION" && n.kind == "constant")
    );
    assert!(run_targets.iter().any(|n| n.name == "@field"));
    assert!(inner_targets.iter().any(|n| n.name == "value"));
    assert!(
        flow.iter()
            .any(|e| e.source == run && e.relation == "reads")
    );
    assert!(
        flow.iter()
            .any(|e| e.source == run && e.relation == "writes")
    );
    assert!(flow.iter().all(|e| nodes.contains_key(&e.target)));
    assert!(
        !records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.relation == "reads" || u.relation == "writes"))
    );
}

#[test]
fn blocks_closed_inside_expressions_preserve_frame_tracking_and_calls() {
    let records = analyze(&[(
        "closers.rb",
        r##"class A
  class B
    def run; end
    def helper; end
  end

  def one
    assert([1].any? do |x|
      x
    end)
    assert([1].any? do |x; scratch|
      scratch = x
    end ) # comment after spaced closer
    ([1].map do |x|
      x
    end ).each do |y|
      y
    end.first
    lines.grep(/#/).each do |line|
      line
    end; items.select { |x| x == "#{fmt("#")}" }.each do |x|
      x
    end; %w[# a].each do |w|
      w
    end
    %w[don't can't].each do |w| # trailing comment after percent literal
      [1].each do |inner|
        inner
      end; end
    # Strings and hash keys containing `do` or `end:` must not drift frames.
    msg = "repository does not exist"
    meta = {
      end: 1
    }
    msg
    meta
  end
end

class B
  def run
    helper
    missing_call
  end

  def helper; end
end
"##,
    )]);
    let nodes = nodes(&records);
    let b_run = id_for(&nodes, "B#run");
    let ab_run = id_for(&nodes, "A::B#run");
    assert_call(&records, &nodes, "B#run", "B#helper");
    assert!(
        records.iter().any(|r| matches!(
            r,
            FactRecord::Unresolved(u)
                if u.source == b_run
                    && u.relation == "calls"
                    && u.expression == "missing_call"
                    && u.reason == "missing-target"
        )),
        "expected B#run to own missing-target for missing_call\n{records:#?}"
    );
    assert!(
        call_targets(&records, &nodes, &ab_run, "calls").is_empty(),
        "nested A::B#run must not receive calls from top-level B#run"
    );
    assert!(
        !records.iter().any(|r| matches!(
            r,
            FactRecord::Unresolved(u) if u.source == ab_run
        )),
        "nested A::B#run must not receive unresolved calls from top-level B#run"
    );
    assert!(
        !records.iter().any(|r| matches!(
            r,
            FactRecord::Unresolved(u) if u.expression == "end)"
        )),
        "block closer `end)` must not be emitted as an unresolved call"
    );
    for record in &records {
        let source = match record {
            FactRecord::Edge(e) => &e.source,
            FactRecord::Unresolved(u) => &u.source,
            FactRecord::Node(_) => continue,
        };
        assert!(nodes.contains_key(source), "dangling source in {record:?}");
    }
}

#[test]
fn ruby_block_headers_preserve_explicit_calls_in_the_enclosing_method() {
    for header in [
        "items.each /#/ do |x|",
        "items.each ?# do |x|",
        "items.each %w[# a] do |x|",
        r#"items.each do |x = "fallback"|"#,
        "items.each do;",
    ] {
        let source = format!(
            "class Host\n  def Helper; end\n  def run\n    {header}\n      inside\n    end\n    Helper()\n    after_block\n  end\n  def after_block; end\nend\n"
        );
        let records = analyze(&[("headers.rb", &source)]);
        let nodes = nodes(&records);
        assert_call(&records, &nodes, "Host#run", "Host#after_block");
        assert_call(&records, &nodes, "Host#run", "Host#Helper");
        let block = id_for(&nodes, "Host#run#block@4");
        assert!(
            records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if u.source == block && u.expression == "inside")),
            "{header}"
        );
    }
}

#[test]
fn control_flow_retains_method_ownership_for_calls_and_locals() {
    for header in [
        "while ready",
        "while ready do",
        "until ready do",
        "for item in items do",
        "if ready",
        "unless ready",
        "begin",
    ] {
        let source = format!(
            "class Host\n  def run\n    x = 1\n    {header}\n      x\n      inside()\n    end # comment\n    \u{4f60}\u{597d}()\n  end\n  def inside; end\n  def \u{4f60}\u{597d}; end\nend\n"
        );
        let records = analyze(&[("control.rb", &source)]);
        let nodes = nodes(&records);
        assert_call(&records, &nodes, "Host#run", "Host#inside");
        assert_call(&records, &nodes, "Host#run", "Host#\u{4f60}\u{597d}");
        assert!(
            !nodes
                .values()
                .any(|node| node.qualified_name.contains("#block@")),
            "{header}"
        );
    }
}

#[test]
fn nested_block_headers_and_multiline_literal_text_preserve_scope() {
    let records = analyze(&[(
        "nested.rb",
        r#"
class Host
  def run
    outer do inner do
      inside()
    end; end
    helper()
    message = "example
end # comment
def phantom
"
    after_literal()
  end
  def helper; end
  def after_literal; end
end
"#,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    assert_call(&records, &nodes, "Host#run", "Host#after_literal");
    assert_eq!(
        nodes
            .values()
            .filter(|n| n.qualified_name.starts_with("Host#run#block@"))
            .count(),
        2
    );
    assert!(
        !nodes
            .values()
            .any(|node| node.name == "phantom" || node.qualified_name == "helper")
    );
}

#[test]
fn control_closers_are_masked_by_token_even_when_the_row_is_shared() {
    let records = analyze(&[(
        "shared.rb",
        r#"
class Host
  def run
    if ready
      if ready
        1
      end; end
    helper()
    if ready
      endpoint = 1; end
    endpoint
  end
  def helper; end
end
"#,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    let run = id_for(&nodes, "Host#run");
    for relation in ["writes", "reads"] {
        assert!(
            records
                .iter()
                .any(|record| matches!(record, FactRecord::Edge(edge)
                    if edge.source == run && edge.relation == relation
                    && nodes.get(&edge.target).is_some_and(|node| node.name == "endpoint")
                )),
            "{relation}"
        );
    }
}

#[cfg(unix)]
#[test]
fn ruby_named_directory_link_is_not_a_source_file() {
    let root = repository(&[("host.rb", "class Host; end")]);
    std::os::unix::fs::symlink(&root.path, root.path.join("cache.rb")).unwrap();
    let records = analyze_root(&root.path);
    assert!(nodes(&records).values().any(|n| n.qualified_name == "Host"));
}

#[test]
fn class_blocks_literal_fragments_and_inline_closers_keep_method_ownership() {
    let records = analyze(&[(
        "scopes.rb",
        r##"class Host
  items.each do |item|
    item
  end # iteration
  def run
    words = %w[example
end # literal
]
    symbols = %i[example
end # literal
]
    assert([1].any? do |x|
      x; end)
    missing_call
    helper()
  end
  def helper; end
end
"##,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    let run = id_for(&nodes, "Host#run");
    assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.source == run && u.expression == "missing_call")));
    assert!(!nodes.values().any(|n| n.qualified_name == "run"));
}

#[test]
fn multiline_regex_masks_the_options_and_keeps_interpolation() {
    let records = analyze(&[(
        "regex.rb",
        r##"class Host
  def im; end
  def helper; end
  def run
    %r{
      #{helper()}
noise}im
  end
end
"##,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    let run = id_for(&nodes, "Host#run");
    assert!(
        !call_targets(&records, &nodes, &run, "calls")
            .iter()
            .any(|target| target == "Host#im")
    );
}

#[test]
fn recovered_nested_heredoc_preserves_calls_and_marks_incomplete_analysis() {
    let records = analyze(&[(
        "nested.rb",
        r##"class Host
  def helper; end
  def run
    x = <<~OUTER
      #{<<~INNER.strip}
        inner
      INNER
    OUTER
    helper()
  end
end
"##,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    let file = id_for(&nodes, "nested.rb");
    assert!(records.iter().any(|record| matches!(record, FactRecord::Unresolved(item)
        if item.source == file && item.reason == "incomplete-analysis" && item.expression == "nested.rb")));
}

#[test]
fn shorthand_interpolation_reads_variables_without_reading_literal_text() {
    let records = analyze(&[(
        "shorthand.rb",
        r##"class Host
  def run
    text = "
@literal #@quoted
"
    other = <<~TEXT
      @literal #@document #@@shared
    TEXT
  end
end
"##,
    )]);
    let nodes = nodes(&records);
    let run = id_for(&nodes, "Host#run");
    let reads = |name: &str| {
        records.iter().any(|record| {
            matches!(record,
        FactRecord::Edge(e) if e.source == run && e.relation == "reads"
            && nodes.get(&e.target).is_some_and(|node| node.name == name))
        })
    };
    for name in ["@quoted", "@document", "@@shared"] {
        assert!(reads(name), "{name}");
    }
    assert!(!reads("@literal"));
}

#[test]
fn postfix_calls_after_control_and_block_closers_keep_dynamic_evidence() {
    let records = analyze(&[(
        "postfix.rb",
        r#"class Host
  def run
    value = begin
      Object.new
    end.foo()
    items.map do |item|
      item
    end.bar()
  end
end
"#,
    )]);
    let nodes = nodes(&records);
    let run = id_for(&nodes, "Host#run");
    for suffix in [".foo", ".bar"] {
        assert!(
            records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if u.source == run && u.relation == "calls" && u.reason == "dynamic-target"
                && u.expression.ends_with(suffix))),
            "{suffix}"
        );
    }
}

#[test]
fn blocks_on_headers_and_multiline_interpolation_preserve_call_sources() {
    let records = analyze(&[(
        "headers.rb",
        r##"class Host; items.each do
    item
  end # iteration
  def run; items.each do
    inside
  end # iteration
    text = "
text #{ helper() }
"
    after_call()
  end
  def helper; end
  def after_call; end
end
Result = Struct.new(:value) do; items.each do
    item
  end # iteration
  def run
    helper()
  end
  def helper; end
end
class Tail
  def finish; end
end
"##,
    )]);
    let nodes = nodes(&records);
    assert_call(&records, &nodes, "Host#run", "Host#helper");
    assert_call(&records, &nodes, "Host#run", "Host#after_call");
    assert_call(&records, &nodes, "Result#run", "Result#helper");
    let block = id_for(&nodes, "Host#run#block@4");
    assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.source == block && u.expression == "inside")));
    assert!(nodes.values().any(|n| n.qualified_name == "Tail#finish"));
    assert!(!nodes.values().any(|n| n.qualified_name == "run"));
}

#[test]
fn comments_and_interpolated_control_flow_keep_the_method_frame() {
    let records = analyze(&[(
        "comment.rb",
        r##"class Host
  def run
=begin
end # example
=end
    first()
    doc = <<~TEXT
      #{
        if ready
          helper()
        end # branch
      }
    TEXT
    after_call()
  end
  def first; end
  def helper; end
  def after_call; end
end
"##,
    )]);
    let nodes = nodes(&records);
    for target in ["Host#first", "Host#helper", "Host#after_call"] {
        assert_call(&records, &nodes, "Host#run", target);
    }
}

#[test]
fn bare_do_blocks_and_heredocs_preserve_namespace_and_valid_sources() {
    let records = analyze(&[(
        "parity_and_heredoc.rb",
        r##"class Outer
  def before_nested
    [1].each do |item|
      item
    end # comment after bare end
    doc = <<~RUBY
      text #{inline_call()} and #{second_call()}
      #{
        interpolated_call()
      }
      class Fake
        def phantom
          missing_inside_heredoc
        end
    RUBY
    doc
  end

  def inline_call; end
  def second_call; end
  def interpolated_call; end

  class Nested
    def work
      nested_helper
    end

    def nested_helper; end
  end
end
"##,
    )]);
    let nodes = nodes(&records);
    assert!(!nodes.values().any(|n| n.qualified_name.contains("phantom")));
    for target in [
        "Outer#inline_call",
        "Outer#second_call",
        "Outer#interpolated_call",
    ] {
        assert_call(&records, &nodes, "Outer#before_nested", target);
    }
    assert!(
        !nodes.values().any(|n| n.qualified_name == "Nested#work"),
        "bare do...end must not pop Outer namespace in discovery pass"
    );
    assert_call(
        &records,
        &nodes,
        "Outer::Nested#work",
        "Outer::Nested#nested_helper",
    );
    for record in &records {
        let source = match record {
            FactRecord::Edge(e) => &e.source,
            FactRecord::Unresolved(u) => &u.source,
            FactRecord::Node(_) => continue,
        };
        assert!(nodes.contains_key(source), "dangling source in {record:?}");
    }
}

#[test]
fn external_superclasses_emit_unresolved_without_dangling_extends_edges() {
    let records = analyze(&[
        (
            "lib/base.rb",
            "module App\n  class Base\n  end\nend\nclass RootBase\nend\n",
        ),
        (
            "lib/models.rb",
            concat!(
                "module App\n",
                "  class Child < Base\n",
                "  end\n",
                "  class RootChild < ::RootBase\n",
                "  end\n",
                "  class ExternalError < StandardError\n",
                "  end\n",
                "  class ActiveModel < ActiveRecord::Base\n",
                "  end\n",
                "end\n",
            ),
        ),
    ]);
    let nodes = nodes(&records);

    // Every emitted edge must have both endpoints present in nodes (no dangling edges).
    for record in &records {
        if let FactRecord::Edge(edge) = record {
            assert!(
                nodes.contains_key(&edge.source),
                "dangling edge source in {edge:?}"
            );
            assert!(
                nodes.contains_key(&edge.target),
                "dangling edge target in {edge:?}"
            );
        }
    }

    let child = id_for(&nodes, "App::Child");
    let base = id_for(&nodes, "App::Base");
    let root_child = id_for(&nodes, "App::RootChild");
    let root_base = id_for(&nodes, "RootBase");
    let ext_err = id_for(&nodes, "App::ExternalError");
    let active_model = id_for(&nodes, "App::ActiveModel");

    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.relation == "extends" && e.source == child && e.target == base)));
    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.relation == "extends" && e.source == root_child && e.target == root_base)));

    assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.relation == "extends"
            && u.source == ext_err
            && u.expression == "StandardError"
            && u.reason == "missing-target"
            && u.candidate_name.as_deref() == Some("StandardError")
            && u.candidate_namespace.is_none())));
    assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.relation == "extends"
            && u.source == active_model
            && u.expression == "ActiveRecord::Base"
            && u.reason == "missing-target"
            && u.candidate_name.as_deref() == Some("Base")
            && u.candidate_namespace.as_deref() == Some("ActiveRecord"))));
}

#[test]
fn absolute_superclasses_refresh_when_another_file_changes() {
    let root = repository(&[
        ("a.rb", "class Child < ::Base; end\n"),
        ("z.rb", "# no base yet\n"),
    ]);
    let unresolved = |records: &[FactRecord]| {
        records.iter().any(|r|
        matches!(r, FactRecord::Unresolved(u) if u.relation == "extends" && u.expression == "::Base"))
    };
    assert!(unresolved(&analyze_root(&root.path)));
    let incremental = || {
        AdapterHost::new("adapters")
            .analyze(&AdapterRequest {
                language: "ruby".into(),
                repository: root.path.clone(),
                mode: lexicon::AdapterMode::Incremental,
                changed_files: vec!["z.rb".into()],
                ..Default::default()
            })
            .unwrap()
    };
    write(&root.path, "z.rb", "class ::Base; end\n");
    let full = analyze_root(&root.path);
    let types = nodes(&full);
    let child = id_for(&types, "Child");
    let base = id_for(&types, "Base");
    let extends = |records: &[FactRecord]| {
        records.iter().any(|r|
        matches!(r, FactRecord::Edge(e) if e.relation == "extends" && e.source == child && e.target == base))
    };
    assert!(extends(&full));
    assert!(extends(&incremental().records));
    write(&root.path, "z.rb", "# removed base\n");
    assert!(unresolved(&incremental().records));
}

#[test]
fn ruby_imports_require_exact_methods_and_static_targets() {
    let records = analyze(&[
        (
            "main.rb",
            r##"require "json"
require_relative('lib/real')
def require_feature(name)
  name
end
require_feature('ghost')
require File.join('lib', 'loader')
require "plugins/#{name}"
require_relative(path)
require 'literal#{text}'
"##,
        ),
        ("lib/real.rb", "class Real; end"),
    ]);
    let mut found = nodes(&records)
        .values()
        .filter(|n| n.kind == "import")
        .map(|n| n.name.clone())
        .collect::<Vec<_>>();
    found.sort();
    assert_eq!(found, ["json", "lib/real", "literal#{text}"]);
    assert_eq!(records.iter().filter(|r| matches!(r,FactRecord::Unresolved(u) if u.relation=="imports" && u.reason=="dynamic-target")).count(),3);
    assert!(records.iter().any(|r|matches!(r,FactRecord::Edge(e) if e.relation=="depends-on" && e.target==lexicon::node_id("ruby","file","lib/real.rb"))));
}

#[test]
fn relative_dependency_keeps_non_utf8_discovered_target() {
    let root = repository(&[("main.rb", "require_relative 'support'\n")]);
    std::fs::write(
        root.path.join("support.rb"),
        b"# encoding: ISO-8859-1\n# \xe9\n",
    )
    .unwrap();
    let records = analyze_root(&root.path);
    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.relation=="depends-on" && e.target==lexicon::node_id("ruby","file","support.rb"))));
}

// --- semantic-facts-v1 (rescue handlers; no outcome-obligations) ------------

fn semantic_names(records: &[FactRecord]) -> BTreeMap<String, usize> {
    let mut names = BTreeMap::new();
    for record in records {
        if let FactRecord::Node(n) = record
            && n.kind == "protocol"
        {
            *names.entry(n.name.clone()).or_insert(0) += 1;
        }
    }
    names
}

const SEMANTIC_RUBY: &str = r#"class App
  def work
    begin
      risky
    rescue => e
    end
    next_work
  end

  def handlers
    begin
      risky
    rescue => e
      raise
    end

    begin
      risky
    rescue => e
      Rails.logger.error("failed")
    end

    begin
      risky
    rescue => e
      retry
    end

    foo rescue nil
    foo rescue :default
  end
end
"#;

#[test]
fn ruby_semantic_rescue_handlers_and_no_outcome_obligations() {
    let records = analyze(&[("app.rb", SEMANTIC_RUBY)]);
    let names = semantic_names(&records);

    // Capability excludes outcome-obligations (fail closed for dynamic typing).
    assert_eq!(
        names["semantic-capabilities:ruby:control-flow,error-handling,calls,source-spans"],
        1
    );
    assert!(names.keys().all(|k| !k.contains("outcome")));
    assert!(names.keys().all(|k| !k.contains("outcome-obligations")));

    // 4 rescue clauses + 2 rescue modifiers.
    assert_eq!(names["error-handler:ruby"], 6);
    assert_eq!(names["error-action:propagate"], 1);
    assert_eq!(names["error-action:record"], 1);
    // retry + `rescue :default` fallback.
    assert_eq!(names["error-action:recover"], 2);
    assert_eq!(names["error-flow:fallback"], 1);
    assert_eq!(names["error-flow:continuation"], 1);
}

#[test]
fn ruby_semantic_generated_source_emits_nothing_and_is_deterministic() {
    let generated = analyze(&[(
        "gen.rb",
        "# AUTO-GENERATED FILE -- do not edit\nbegin\n  risky\nrescue => e\nend\n",
    )]);
    assert_eq!(semantic_names(&generated).len(), 0);

    let root = repository(&[("app.rb", SEMANTIC_RUBY)]);
    let first = analyze_root(&root.path);
    let second = analyze_root(&root.path);
    assert_eq!(first, second);
}
