use olifant_engine::classify::*;

fn k(sql: &str) -> Kind {
    classify(sql).kind
}

#[test]
fn reads() {
    for s in ["select 1", "select * from t where a = 'x;y'", "with c as (select 1) select * from c", "values (1)", "table t", "show search_path", "set search_path to a", "explain select 1", "explain (analyze false) select 1", "explain analyze select 1", "copy t to stdout"] {
        assert_eq!(k(s), Kind::Read, "{s}");
    }
}

#[test]
fn writes() {
    for s in ["insert into t values (1)", "update t set a = 1", "delete from t", "select * into t2 from t", "with x as (insert into t values (1) returning *) select * from x", "explain analyze delete from t", "explain (analyze, buffers) update t set a = 1", "copy t from stdin", "merge into t using s on true when matched then delete"] {
        assert_eq!(k(s), Kind::Write, "{s}");
    }
}

#[test]
fn structure_and_the_rest() {
    for s in ["create table t (a int)", "alter table t add column b int", "drop table t", "truncate t", "vacuum", "create function f() returns int language sql as 'select 1'", "do $$ begin end $$", "call p()", "grant select on t to u"] {
        assert_eq!(k(s), Kind::Ddl, "{s}");
    }
}

#[test]
fn transactions() {
    assert_eq!(k("begin"), Kind::Transaction(TxnControl::Begin));
    assert_eq!(k("start transaction read only"), Kind::Transaction(TxnControl::Begin));
    assert_eq!(k("commit"), Kind::Transaction(TxnControl::Commit));
    assert_eq!(k("end"), Kind::Transaction(TxnControl::Commit));
    assert_eq!(k("rollback"), Kind::Transaction(TxnControl::Rollback));
    assert_eq!(k("savepoint a"), Kind::Transaction(TxnControl::Savepoint));
    assert_eq!(k("rollback to a"), Kind::Transaction(TxnControl::Savepoint));
}

#[test]
fn only_plain_selects_are_cursorable() {
    assert!(classify("select 1").cursorable);
    assert!(classify("with c as (select 1) select * from c").cursorable);
    assert!(classify("values (1),(2)").cursorable);
    assert!(!classify("select * into t2 from t").cursorable);
    assert!(!classify("insert into t values (1) returning *").cursorable);
    assert!(!classify("explain select 1").cursorable);
    assert!(!classify("show all").cursorable);
}

#[test]
fn unparsable_text_is_flagged_not_guessed() {
    assert_eq!(k("selec 1"), Kind::Unparsed);
    assert_eq!(k(""), Kind::Unparsed);
}

#[test]
fn changes_database_follows_kind() {
    assert!(classify("delete from t").changes_database());
    assert!(classify("create table t()").changes_database());
    assert!(!classify("select 1").changes_database());
    assert!(!classify("begin").changes_database());
    assert_eq!(classify("create table t()").verb, "CREATE");
    assert_eq!(classify("alter table t add column b int").verb, "ALTER");
}
