use olifant_engine::split::*;

fn sqls(script: &str) -> Vec<String> {
    split(script).into_iter().map(|s| s.sql).collect()
}

#[test]
fn simple_statements() {
    assert_eq!(sqls("select 1; select 2;\nselect 3"), ["select 1", "select 2", "select 3"]);
}

#[test]
fn semicolons_inside_strings_and_comments_do_not_split() {
    let s = "select 'a;b'; -- trailing; comment\nselect \"x;y\" from t; /* c; d */ select 3";
    assert_eq!(split(s).len(), 3, "{:?}", sqls(s));
    assert_eq!(sqls(s)[0], "select 'a;b'");
}

#[test]
fn dollar_quoted_function_body_is_one_statement() {
    let f = "create function f() returns int language plpgsql as $$ begin perform 1; return 2; end; $$";
    let s = format!("{f};\nselect f();");
    let v = sqls(&s);
    assert_eq!(v.len(), 2, "{v:?}");
    assert_eq!(v[0], f);
    assert_eq!(v[1], "select f()");
}

#[test]
fn tagged_dollar_quotes() {
    let s = "do $body$ begin raise notice 'x;y'; end $body$; select 1";
    assert_eq!(split(s).len(), 2);
}

#[test]
fn begin_atomic_body_is_one_statement() {
    let s = "create function g() returns int language sql begin atomic select 1; select 2; end; select 3";
    let v = sqls(s);
    assert_eq!(v.len(), 2, "{v:?}");
}

#[test]
fn comments_only_and_empty_pieces_are_dropped() {
    assert!(split("").is_empty());
    assert!(split("  ;;  ").is_empty());
    assert!(split("-- nothing here\n").is_empty());
    assert_eq!(sqls("-- lead\nselect 1; -- tail"), ["select 1"]);
}

#[test]
fn a_syntax_error_does_not_stop_the_other_statements() {
    let v = sqls("select 1; selec 2; select 3");
    assert_eq!(v, ["select 1", "selec 2", "select 3"]);
}

#[test]
fn offsets_point_at_the_statement_text() {
    let script = "select 1;\n  select 22 ;\nselect 333";
    for s in split(script) {
        assert_eq!(&script[s.start..s.end], s.sql);
    }
}

#[test]
fn statement_under_the_cursor() {
    let script = "select 1;\nselect 22;\nselect 333";
    let st = split(script);
    let at = |o| statement_at(&st, o).unwrap().sql.as_str();
    assert_eq!(at(0), "select 1");
    assert_eq!(at(9), "select 1", "the newline after the first statement picks the one before");
    assert_eq!(at(12), "select 22");
    assert_eq!(at(script.len()), "select 333");
    assert!(statement_at(&[], 0).is_none());
}

#[test]
fn statements_in_a_selection() {
    let script = "select 1;\nselect 22;\nselect 333";
    let st = split(script);
    let sel = statements_in(&st, 5, 25);
    assert_eq!(sel.iter().map(|s| s.sql.as_str()).collect::<Vec<_>>(), ["select 1", "select 22", "select 333"]);
    let one = statements_in(&st, 10, 15);
    assert_eq!(one.len(), 1);
}

#[test]
fn broken_script_still_respects_quotes_and_dollar_quotes() {
    let s = "select 1; selec 'a;b' $$x;y$$ \"q;r\"; select E'it\\'s;ok'; select 3";
    let v = sqls(s);
    assert_eq!(v.len(), 4, "{v:?}");
    assert_eq!(v[1], "selec 'a;b' $$x;y$$ \"q;r\"");
    assert_eq!(v[2], "select E'it\\'s;ok'");
}
