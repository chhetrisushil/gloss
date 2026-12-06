//! Runs the step page's JavaScript under node: its self-test, and its model against Rust's on
//! every step case.

mod run_support;
mod step_support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use run_support::TempDir;
// Every trace case's program: the JS twin and the view must agree with Rust on all of them (M1).
use step_support::{MIN_TRACE_CASES, replay, timeline_of, trace_cases};

#[derive(Debug, PartialEq)]
enum NodePolicy {
    Run,
    Skip,
    Fail,
}

/// `Run` if node exists; otherwise `Fail` in CI, else `Skip`.
fn node_policy(have_node: bool, in_ci: bool) -> NodePolicy {
    match (have_node, in_ci) {
        (true, _) => NodePolicy::Run,
        (false, true) => NodePolicy::Fail,
        (false, false) => NodePolicy::Skip,
    }
}

const SKIP: &str = "SKIPPED: node not found; the step page's JavaScript was not run";

/// True if node can run; false after a visible skip; panics when node is missing in CI.
/// Only a missing node is a policy matter; any other failure to start is a failure.
fn node_runs() -> bool {
    let probe = Command::new("node").arg("--version").output();
    let have_node = !matches!(&probe, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    match node_policy(have_node, std::env::var_os("CI").is_some()) {
        NodePolicy::Skip => {
            let _ = writeln!(std::io::stderr(), "{SKIP}");
            false
        }
        NodePolicy::Fail => panic!("{SKIP}"),
        NodePolicy::Run => true,
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn node(args: &[&Path]) -> Output {
    Command::new("node")
        .arg("tests/step_web/check.js")
        .args(args)
        .current_dir(root())
        .output()
        .expect("node starts")
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Writes `data.json`, `states.json` and `page.html` for the case `program` into `dir`.
fn write_case(program: &Path, dir: &Path) {
    let name = program.display();
    let stem = program.file_stem().unwrap().to_string_lossy().into_owned();
    let (checked, t) = timeline_of(program).unwrap_or_else(|e| panic!("{name}: {e}"));
    write_timeline(&checked, &t, &stem, dir);
}

/// Writes `data.json`, `states.json` and `page.html` for the timeline `t` of `checked`.
fn write_timeline(checked: &gloss::Checked, t: &gloss::step::Timeline, stem: &str, dir: &Path) {
    let name = stem;
    std::fs::write(dir.join("data.json"), t.data_json()).unwrap();
    std::fs::write(dir.join("page.html"), checked.step_page(stem, t)).unwrap();
    let (_, dumps) = replay(t).unwrap_or_else(|e| panic!("{name}: {e}"));
    let list = |f: &dyn Fn(usize) -> usize| {
        let v: Vec<String> = (0..=t.steps.len()).map(|p| f(p).to_string()).collect();
        v.join(",")
    };
    // A program in several files also says which heading the source panel has at each position
    // (R7): the step's own file at a leave, else the cursor's feature's file.
    let heads = if t.used.is_empty() {
        String::new()
    } else {
        let head = |m: &gloss::step::Model, p: usize| {
            let unit = match (p, m.cursor.end) {
                (p, true) if p > 0 => t.steps[p - 1].unit,
                _ => t
                    .features
                    .iter()
                    .find(|f| f.name == m.cursor.feature)
                    .map_or(0, |f| f.unit),
            };
            match unit {
                0 => "\"Source\"".to_string(),
                n => format!("\"Source {}\"", t.used[n - 1].0),
            }
        };
        let mut m = t.initial();
        let mut heads = vec![head(&m, 0)];
        for (i, step) in t.steps.iter().enumerate() {
            step.changes.iter().for_each(|c| m.apply(c).unwrap());
            heads.push(head(&m, i + 1));
        }
        format!(",\"heads\":[{}]", heads.join(","))
    };
    let json = format!(
        "{{\"states\":[{}],\"depth\":[{}],\"over\":[{}],\"out\":[{}]{heads}}}",
        dumps.join(","),
        list(&|p| t.depth_at(p)),
        list(&|p| t.over(p)),
        list(&|p| t.out(p))
    );
    std::fs::write(dir.join("states.json"), json).unwrap();
}

fn case(name: &str) -> PathBuf {
    root()
        .join("tests/step_cases")
        .join(format!("{name}.gloss"))
}

#[test]
fn policy_runs_when_node_exists_and_otherwise_fails_in_ci() {
    assert_eq!(node_policy(true, false), NodePolicy::Run);
    assert_eq!(node_policy(true, true), NodePolicy::Run);
    assert_eq!(node_policy(false, true), NodePolicy::Fail);
    assert_eq!(node_policy(false, false), NodePolicy::Skip);
}

#[test]
fn the_models_self_test_passes_under_node() {
    if !node_runs() {
        return;
    }
    let out = node(&[Path::new("--self-test")]);
    assert!(out.status.success(), "self-test failed: {}", text(&out));
    assert!(text(&out).contains("self-test ok"), "{}", text(&out));
}

#[test]
fn the_view_shows_the_step_and_its_caption_and_moves_with_next_and_back() {
    if !node_runs() {
        return;
    }
    let dir = TempDir::new("step-web-view");
    write_case(&case("show_markup"), &dir.0);
    let out = view_check(&dir.0, &[]);
    assert!(out.status.success(), "view check failed: {}", text(&out));
    assert!(text(&out).contains("view ok"), "{}", text(&out));
}

/// Runs `view_check.js` on the case files in `dir`, then the extra arguments (model.js, view.js).
fn view_check(dir: &Path, extra: &[&Path]) -> Output {
    Command::new("node")
        .arg("tests/step_web/view_check.js")
        .args(["data.json", "states.json", "page.html"].map(|f| dir.join(f)))
        .args(extra)
        .current_dir(root())
        .output()
        .expect("node starts")
}

#[test]
fn a_wrong_mount_line_in_the_page_is_caught() {
    if !node_runs() {
        return;
    }
    let from = "getElementById(\"gloss-data\")";
    let dir = TempDir::new("step-web-view-mut");
    write_case(&case("show_markup"), &dir.0);
    let page = dir.0.join("page.html");
    let html = std::fs::read_to_string(&page).unwrap();
    assert_eq!(html.matches(from).count(), 1, "the mount line occurs once");
    std::fs::write(&page, html.replace(from, "getElementById(\"gloss-dat\")")).unwrap();
    let out = view_check(&dir.0, &[]);
    assert!(!out.status.success(), "a wrong id passed: {}", text(&out));
}

#[test]
fn every_trace_case_runs_forwards_and_back_under_node() {
    if !node_runs() {
        return;
    }
    let cases = trace_cases();
    let mut ran = 0;
    let mut failures = Vec::new();
    for program in &cases {
        let dir = TempDir::new(&format!("step-web-{}", ran));
        write_case(program, &dir.0);
        let out = node(&[&dir.0.join("data.json"), &dir.0.join("states.json")]);
        if !out.status.success() {
            failures.push(format!("{}: {}", program.display(), text(&out)));
        }
        ran += 1;
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(ran >= MIN_TRACE_CASES, "only {ran} trace cases ran");
}

#[test]
fn every_trace_case_renders_its_page_under_node() {
    if !node_runs() {
        return;
    }
    let cases = trace_cases();
    let mut failures = Vec::new();
    for (ran, program) in cases.iter().enumerate() {
        let dir = TempDir::new(&format!("step-web-view-{ran}"));
        write_case(program, &dir.0);
        let out = view_check(&dir.0, &[]);
        if !out.status.success() {
            failures.push(format!("{}: {}", program.display(), text(&out)));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(
        cases.len() >= MIN_TRACE_CASES,
        "only {} trace cases ran",
        cases.len()
    );
}

/// Runs `check.js` on `name` with a copy of model.js in which `from` is replaced by `to` (once).
fn mutated_check(name: &str, from: &str, to: &str) -> String {
    let model = root().join("src/step/web/model.js");
    let src = std::fs::read_to_string(&model).unwrap();
    assert_eq!(
        src.matches(from).count(),
        1,
        "{from} occurs once in model.js"
    );
    let dir = TempDir::new(&format!("step-web-mut-{name}"));
    let changed = dir.0.join("model.js");
    std::fs::write(&changed, src.replace(from, to)).unwrap();
    write_case(&case(name), &dir.0);
    let out = node(&[
        &dir.0.join("data.json"),
        &dir.0.join("states.json"),
        &changed,
    ]);
    assert!(!out.status.success(), "a changed model.js passed on {name}");
    text(&out)
}

#[test]
fn a_changed_model_js_is_caught() {
    if !node_runs() {
        return;
    }
    // The one append in model.js becomes a prepend.
    let msg = mutated_check("loop_list", ".push(", ".unshift(");
    assert!(msg.contains("case differs at position"), "{msg}");
    // A wrong `over`: it stops on a call's own depth, not one at most as deep.
    let msg = mutated_check("call_recursion", "d <= here", "d < here");
    assert!(msg.contains("(over)"), "{msg}");
}

/// Runs `view_check.js` on `name` with a copy of view.js in which `from` is replaced by `to`
/// (once); the check must fail, and its text is returned.
fn mutated_view(name: &str, from: &str, to: &str) -> String {
    let src = std::fs::read_to_string(root().join("src/step/web/view.js")).unwrap();
    assert_eq!(
        src.matches(from).count(),
        1,
        "{from} occurs once in view.js"
    );
    // Tests run in parallel and several mutate the same case, so each call has its own directory.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = TempDir::new(&format!("step-web-view-mut-{name}-{n}"));
    let changed = dir.0.join("view.js");
    std::fs::write(&changed, src.replace(from, to)).unwrap();
    write_case(&case(name), &dir.0);
    let model = root().join("src/step/web/model.js");
    let out = view_check(&dir.0, &[&model, &changed]);
    assert!(!out.status.success(), "a changed view.js passed on {name}");
    text(&out)
}

#[test]
fn markup_assignment_is_caught() {
    if !node_runs() {
        return;
    }
    let msg = mutated_view(
        "show_markup",
        "label.textContent = ",
        "app.innerHTML = \"x\"; label.textContent = ",
    );
    assert!(msg.contains("markup written"), "{msg}");
}

#[test]
fn the_current_row_is_the_cursors_line_at_every_position() {
    if !node_runs() {
        return;
    }
    // The current mark moves one line down: the check names the position and the rows.
    let msg = mutated_view(
        "loop_list",
        "rows[m.state.cursor[0] - 1] || null",
        "rows[m.state.cursor[0]] || null",
    );
    assert!(msg.contains("view differs at position 0: row"), "{msg}");
    assert!(msg.contains("(current "), "{msg}");
}

#[test]
fn waiting_rows_are_every_open_calls_line_not_only_the_top() {
    if !node_runs() {
        return;
    }
    // Only the top frame's call line is marked: single calls pass, call_recursion's do not. At
    // position 3 the open calls are on lines 8 and 5, and the top one marks only line 5.
    let msg = mutated_view(
        "call_recursion",
        "        wait(unit, f.c, 1);\n",
        "        wait(unit, f.c, 1);\n        if (i > 1) wait(callUnits[i - 1], callLines[i - 1], -1);\n",
    );
    assert!(
        msg.contains("view differs at position 3: row 8 classes (current 1, waiting 8,5)"),
        "{msg}"
    );
}

#[test]
fn source_rows_are_made_once_and_redrawn_in_place() {
    if !node_runs() {
        return;
    }
    // A view that rebuilds every row on each move fails the identity check.
    let rebuild = "source.children.length = 0; rows = data.source.map(function (line, i) { \
        var row = make(source, \"li\", \"row\"); make(row, \"span\", \"no\", String(i + 1)); \
        make(row, \"span\", \"code\", line); return row; }); current = null;";
    let msg = mutated_view(
        "loop_list",
        "function render() {",
        &format!("function render() {{ {rebuild}"),
    );
    assert!(msg.contains("is rebuilt"), "{msg}");
    // A view that scrolls a second time on each move fails the call count.
    let msg = mutated_view(
        "loop_list",
        "current.scrollIntoView({ block: \"nearest\" });",
        "current.scrollIntoView({ block: \"nearest\" }); current.scrollIntoView({ block: \"nearest\" });",
    );
    assert!(msg.contains("scrollIntoView calls per row"), "{msg}");
}

#[test]
fn over_done_as_next_fails_on_call_recursion() {
    if !node_runs() {
        return;
    }
    let msg = mutated_view(
        "call_recursion",
        "over: model.over(data, m.pos)",
        "over: m.pos + 1",
    );
    assert!(msg.contains("(over)"), "{msg}");
}

#[test]
fn a_toolbar_that_moves_without_redrawing_is_caught() {
    if !node_runs() {
        return;
    }
    let msg = mutated_view(
        "loop_list",
        "        show(to);\n",
        "        model.step(m, Math.max(0, Math.min(last, to)));\n",
    );
    assert!(msg.contains("'step 1 of 2'"), "{msg}");
}

#[test]
fn a_key_handler_that_ignores_shift_is_caught() {
    if !node_runs() {
        return;
    }
    let msg = mutated_view(
        "loop_list",
        "if (e.ctrlKey || e.altKey || e.metaKey) return;",
        "if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;",
    );
    assert!(msg.contains("is prevented"), "{msg}");
}

#[test]
fn a_key_handler_that_ignores_modifiers_is_caught() {
    if !node_runs() {
        return;
    }
    let msg = mutated_view(
        "loop_list",
        "if (e.ctrlKey || e.altKey || e.metaKey) return;",
        "",
    );
    assert!(msg.contains("not prevented"), "{msg}");
}

#[test]
fn the_calls_are_the_frames_bottom_up() {
    if !node_runs() {
        return;
    }
    // call_recursion has start and three gcd frames open at once.
    let dir = TempDir::new("step-web-view-calls");
    write_case(&case("call_recursion"), &dir.0);
    let out = view_check(&dir.0, &[]);
    assert!(out.status.success(), "view check failed: {}", text(&out));
    assert!(text(&out).contains("frames most 4"), "{}", text(&out));
    let msg = mutated_view(
        "call_recursion",
        "var row = make(calls, \"li\", \"frame\");",
        "var row = make(calls, \"li\", \"frame\"); calls.children.unshift(calls.children.pop());",
    );
    assert!(
        msg.contains("view differs at position 1: Expected values to be strictly deep-equal"),
        "{msg}"
    );
}

#[test]
fn clicking_a_frame_shows_its_values() {
    if !node_runs() {
        return;
    }
    // A panel that always shows the top frame passes every unclicked position.
    let msg = mutated_view(
        "call_recursion",
        "var shown = selected === null ? frames.length - 1 : selected;",
        "var shown = frames.length - 1;",
    );
    assert!(
        msg.contains(
            "view differs at position 1 after clicking call row 0: the shown frame's name"
        ),
        "{msg}"
    );
    assert!(msg.contains("'gcd' !== 'start'"), "{msg}");
}

#[test]
fn the_selection_resets_on_a_move() {
    if !node_runs() {
        return;
    }
    // A selection kept across a move leaves a row selected after the click and then next.
    let msg = mutated_view(
        "call_recursion",
        "if (selected !== null) {\n        if (callRows[selected] !== undefined) \
         callRows[selected].classList.remove(\"selected\");\n        selected = null;\n      }\n",
        "",
    );
    assert!(
        msg.contains(
            "view differs at position 1 after a move from a click on call row 0: call row 0 classes"
        ),
        "{msg}"
    );
}

/// Runs `view_check.js` on `name` with the real files; it must pass.
fn checked_view(name: &str) {
    let dir = TempDir::new(&format!("step-web-view-ok-{name}"));
    write_case(&case(name), &dir.0);
    let out = view_check(&dir.0, &[]);
    assert!(
        out.status.success(),
        "view check failed on {name}: {}",
        text(&out)
    );
}

#[test]
fn values_are_text_in_nested_boxes() {
    if !node_runs() {
        return;
    }
    checked_view("nested_grid");
    checked_view("nested_linked_list");
    checked_view("file_load_rows");
    // A list drawn without its cells is not nested boxes.
    let msg = mutated_view(
        "nested_grid",
        "draw(make(box, \"div\", at.indexOf(k) >= 0 ? \"cell marker\" : \"cell\"), v.list[k - 1],",
        "draw(box, v.list[k - 1],",
    );
    assert!(msg.contains("a cell: text"), "{msg}");
}

#[test]
fn a_text_with_quotes_is_shown_as_show_writes_it() {
    if !node_runs() {
        return;
    }
    // Quotes doubled, a newline and markup kept; an undoubled quote is caught on every case.
    let msg = mutated_view(
        "show_markup",
        "'\"' + v.text.replace(/\"/g, '\"\"') + '\"'",
        "'\"' + v.text + '\"'",
    );
    assert!(
        msg.contains("Expected values to be strictly deep-equal"),
        "{msg}"
    );
    assert!(msg.contains("say \"\"hi\"\""), "{msg}");
}

#[test]
fn a_table_is_redrawn_only_when_a_step_touches_it() {
    if !node_runs() {
        return;
    }
    // A view that rebuilds every table on each move fails the identity check.
    let msg = mutated_view(
        "file_load_rows",
        "if (dirty === null || dirty.indexOf(i) >= 0) tableValues(i);",
        "tableValues(i);",
    );
    assert!(
        msg.contains("a frame variable's step keeps the boxes, table 0"),
        "{msg}"
    );
    // A view that misses a touched table leaves a stale box.
    let msg = mutated_view("file_load_rows", "touched(Math.min(from, m.pos))", "[]");
    assert!(msg.contains("setting A redraws only A, table 0"), "{msg}");
}

#[test]
fn long_lists_are_cut_and_the_marked_cell_is_kept() {
    if !node_runs() {
        return;
    }
    // The real view passes the generated lists.
    checked_view("show_markup");
    // A cut that drops the marked cell from the hidden middle.
    let from = "if (k > lo && k <= hi) { gap(k - 1 - prev); plan.push(k); prev = k; }";
    let msg = mutated_view("show_markup", from, "");
    assert!(msg.contains("the marked cell is drawn"), "{msg}");
    // N counted as the length minus 5, not minus 10.
    let msg = mutated_view("show_markup", "gap(hi - prev);", "gap(n - 5);");
    assert!(msg.contains("a long list: its ends and the count"), "{msg}");
    // Only the first mark of a list honoured.
    let from = "return items.sort(function (a, b) { return a - b; });";
    let msg = mutated_view("show_markup", from, &from.replace(");", ").slice(0, 1);"));
    assert!(msg.contains("two marks"), "{msg}");
    // A move that does not move counted as a jump; a shrunk list kept open.
    let msg = mutated_view(
        "show_markup",
        "set !== frameSet || d > 1",
        "set !== frameSet || d !== 1",
    );
    assert!(
        msg.contains("a move that does not move keeps it open"),
        "{msg}"
    );
    let msg = mutated_view(
        "show_markup",
        "if (n <= SHOWN_MAX) delete expanded[key];",
        "",
    );
    assert!(msg.contains("it starts cut again"), "{msg}");
    // A marker matched by the list's name alone marks every list of that name.
    let msg = mutated_view(
        "show_markup",
        "JSON.stringify(k[1]) === key",
        "k[1][1] === JSON.parse(key)[1]",
    );
    assert!(
        msg.contains("only the inner list the mark's path names"),
        "{msg}"
    );
}

/// A changed view.js must fail the check with `needle` in its message.
fn view_fails(name: &str, from: &str, to: &str, needle: &str) {
    let msg = mutated_view(name, from, to);
    assert!(msg.contains(needle), "{msg}");
}

const CHART_QUERY: &str = "var query = at[2] ? \"[data-end]\" : '[data-line=\"' + at[0] + '\"]';";
const END_SKIP: &str = "if (!at[2] && s.getAttribute(\"data-end\") !== null) return;";

#[test]
fn the_chart_of_the_cursors_feature_is_shown() {
    if !node_runs() {
        return;
    }
    checked_view("call_recursion");
    // After a leave the callee's chart shows, not the top frame's (start's).
    let from = "showChart(cur[1], cur);";
    let to = "showChart(m.state.frames[m.state.frames.length - 1].f, cur);";
    view_fails("call_recursion", from, to, "the shown chart");
}

#[test]
fn exactly_one_box_is_lit_per_line_step() {
    if !node_runs() {
        return;
    }
    // A box lit on a line step that is not the cursor's: the end box shares the last line.
    view_fails("call_recursion", END_SKIP, "", "lit boxes");
    // A selected frame below the top lights nothing.
    let from = "selected === frames.length - 1 && f === cur[1] ? cur : null";
    let to = "cur";
    view_fails("call_recursion", from, to, "chart of frame");
}

#[test]
fn the_end_box_is_lit_on_a_leave_even_when_it_shares_a_line() {
    if !node_runs() {
        return;
    }
    // Lighting by data-line alone lights the end box with the last statement.
    let to = "var query = '[data-line=\"' + at[0] + '\"]';";
    view_fails("call_recursion", CHART_QUERY, to, "lit boxes");
}

#[test]
fn the_condition_shows_its_values_and_result() {
    if !node_runs() {
        return;
    }
    checked_view("check_repeat_while");
    let case = "check_repeat_while";
    view_fails(case, "c[3] ? \"yes\" : \"no\"", "\"yes\"", "the condition");
    view_fails(case, "p[0] + \" =\"", "p[0]", "the condition");
}

#[test]
fn the_output_shows_answers_apart() {
    if !node_runs() {
        return;
    }
    checked_view("ask_then_set");
    let from = "out[i][1] ? \"answer\" : \"line\"";
    view_fails("ask_then_set", from, "\"line\"", "the output lines");
}

#[test]
fn the_failure_is_shown() {
    if !node_runs() {
        return;
    }
    checked_view("fail_item");
    let from = "\"failure \" + f[0]";
    view_fails("fail_item", from, "\"fail \" + f[0]", "failure text");
}

#[test]
fn markup_in_output_is_text() {
    if !node_runs() {
        return;
    }
    checked_view("show_markup");
    // Output split at `<b>` into elements, as a markup parser would, is caught.
    let from =
        "outLines.push(make(output, \"span\", out[i][1] ? \"answer\" : \"line\", out[i][0]));";
    let to = "out[i][0].split(\"<b>\").forEach(function (t, k) { \
        outLines.push(make(output, k > 0 ? \"b\" : \"span\", \"line\", t)); });";
    view_fails("show_markup", from, to, "the output lines");
}

/// Runs `view_check.js` on `call_recursion` with its page changed by `edit`; it must fail with
/// `needle`.
fn page_fails(edit: &dyn Fn(&str) -> String, needle: &str) {
    let dir = TempDir::new(&format!("step-web-view-page-{}", needle.replace(' ', "-")));
    write_case(&case("call_recursion"), &dir.0);
    let page = dir.0.join("page.html");
    let html = std::fs::read_to_string(&page).unwrap();
    let changed = edit(&html);
    assert_ne!(changed, html, "the edit changed nothing");
    std::fs::write(&page, changed).unwrap();
    let out = view_check(&dir.0, &[]);
    assert!(
        !out.status.success(),
        "a changed page passed: {}",
        text(&out)
    );
    assert!(text(&out).contains(needle), "{}", text(&out));
}

#[test]
fn a_page_without_charts_is_refused_by_the_view_check() {
    if !node_runs() {
        return;
    }
    let edit = |h: &str| {
        h.replace(
            "<div class=\"chart\" data-feature=",
            "<div class=\"chartx\" data-feature=",
        )
    };
    page_fails(&edit, "the page holds no chart");
}

#[test]
fn a_chart_the_reader_skips_is_refused_by_the_view_check() {
    if !node_runs() {
        return;
    }
    // One chart div written with two spaces is not read, the other is: the count differs.
    let edit = |h: &str| {
        h.replacen(
            "<div class=\"chart\" data-feature=",
            "<div class=\"chart\"  data-feature=",
            1,
        )
    };
    page_fails(&edit, "every chart read");
}

#[test]
fn a_chart_without_data_line_is_refused_by_the_view_check() {
    if !node_runs() {
        return;
    }
    let edit = |h: &str| h.replace(" data-line=\"", " data-xline=\"");
    page_fails(&edit, "no data-line");
}

#[test]
fn a_selected_caller_after_a_leave_lights_nothing() {
    if !node_runs() {
        return;
    }
    // Lighting the top frame's boxes as a line step on the cursor's line is the old behaviour.
    let from = "selected === frames.length - 1 && f === cur[1] ? cur : null";
    let to = "selected === frames.length - 1 ? [cur[0], cur[1], 0] : null";
    view_fails("call_recursion", from, to, "chart of frame");
}

/// The page of the several-file case `features_across_files`, with its data.
fn multi_page() -> (String, String) {
    let dir = root().join("tests/multi_cases/features_across_files");
    let text = std::fs::read_to_string(dir.join("main.gloss")).unwrap();
    let trace = std::fs::read_to_string(dir.join("main.trace")).unwrap();
    let folder = gloss::program::folder::StdFolder::new(&dir);
    let checked = gloss::check_files("main.gloss", &text, &folder).1.unwrap();
    let t = checked.timeline(&trace).unwrap();
    (checked.step_page("main.gloss", &t), t.data_json())
}

#[test]
fn page_embeds_every_files_source_and_charts() {
    let (page, data) = multi_page();
    assert!(
        data.contains("\"files\":[{\"path\":\"util/math.gloss\""),
        "{data}"
    );
    assert!(
        data.contains("{\"path\":\"greet.gloss\",\"source\":[\"feature hello\""),
        "{data}"
    );
    assert!(page.contains(&data));
    for feature in [
        "start",
        "hello of greet.gloss",
        "twice of util/math.gloss",
        "answer of util/math.gloss",
    ] {
        let tag = format!("<div class=\"chart\" data-feature=\"{feature}\">");
        assert_eq!(page.matches(&tag).count(), 1, "{feature}");
    }
    assert!(
        page.contains("<title>greet.gloss: feature hello</title>"),
        "used chart title"
    );
}

#[test]
fn marker_ids_are_unique_across_files() {
    let (page, _) = multi_page();
    let mut ids: Vec<&str> = page
        .split("<marker id=\"")
        .skip(1)
        .map(|r| &r[..r.find('"').unwrap()])
        .collect();
    assert_eq!(ids.len(), 4, "one marker per chart: {ids:?}");
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4, "{ids:?}");
}

/// Writes the files of the view check for the several-file case `name` of `tests/multi_cases`.
fn write_multi_case(name: &str, dir: &Path) {
    let case = root().join("tests/multi_cases").join(name);
    let text = std::fs::read_to_string(case.join("main.gloss")).unwrap();
    let trace = std::fs::read_to_string(case.join("main.trace")).unwrap();
    let folder = gloss::program::folder::StdFolder::new(&case);
    let checked = gloss::check_files("main.gloss", &text, &folder).1.unwrap();
    let t = checked.timeline(&trace).unwrap();
    write_timeline(&checked, &t, "main", dir);
}

#[test]
fn the_view_follows_the_files_of_the_real_data_of_a_program_in_several_files() {
    if !node_runs() {
        return;
    }
    let dir = TempDir::new("step-web-multi-real");
    write_multi_case("features_across_files", &dir.0);
    let out = view_check(&dir.0, &[]);
    assert!(out.status.success(), "view check failed: {}", text(&out));
    assert!(text(&out).contains("real files ok"), "{}", text(&out));
    // A key the writer renames, or the view stops reading, is no longer a program of several
    // files: the check fails instead of showing the main file throughout.
    let data = dir.0.join("data.json");
    let json = std::fs::read_to_string(&data).unwrap();
    assert_eq!(json.matches("\"files\":").count(), 1);
    std::fs::write(&data, json.replace("\"files\":", "\"filez\":")).unwrap();
    let out = view_check(&dir.0, &[]);
    assert!(
        !out.status.success(),
        "a renamed key passed: {}",
        text(&out)
    );
}

#[test]
fn view_switches_source_to_the_running_file() {
    if !node_runs() {
        return;
    }
    // The view check's hand-made two-file data runs with every case; a view that never leaves
    // the main file fails it at the step inside the used file.
    view_fails(
        "show_markup",
        "function showFile(unit) {",
        "function showFile(unit) { return;",
        "inside the used file",
    );
    // So does one that takes the cursor feature's file at a leave, where the line is the caller's.
    view_fails(
        "show_markup",
        "data.steps[m.pos - 1].u",
        "unitOf[cur[1]]",
        "the leave step shows the call line in the main file",
    );
}
