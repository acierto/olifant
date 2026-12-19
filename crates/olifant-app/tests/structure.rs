use olifant_app::structure::*;
use olifant_catalog::{Constraint, Index};

    #[test]
    fn an_update_reads_like_the_spec_shows_it() {
        let raw = "update \"sales\".\"customers\" set \"full_name\" = 'Ann Lee'::text where \"id\" = '1'::bigint and \"full_name\"  is not distinct from 'Ann'::text returning \"id\"::text, \"full_name\"::text";
        assert_eq!(
            format_change(raw),
            "update \"sales\".\"customers\"\n   set \"full_name\" = 'Ann Lee'\n where \"id\" = '1'\n   and \"full_name\"  is not distinct from 'Ann';"
        );
    }

    #[test]
    fn a_delete_and_an_insert_keep_their_shape() {
        assert_eq!(format_change("delete from s.t where id = '2'::bigint returning id::text"), "delete from s.t\n where id = '2';");
        assert_eq!(
            format_change("insert into s.t (email, name) values ('a@b.c'::text, 'Ida'::text) returning email::text"),
            "insert into s.t (email, name)\nvalues ('a@b.c', 'Ida')\nreturning *;"
        );
    }

    #[test]
    fn quoted_text_is_left_alone() {
        assert_eq!(format_change("delete from s.t where n = 'a and b::c'::text"), "delete from s.t\n where n = 'a and b::c';");
    }

    #[test]
    fn index_columns_and_kind_are_split_out_of_the_definition() {
        let i = Index {
            name: "x".into(),
            definition: "CREATE UNIQUE INDEX customers_email_key ON sales.customers USING btree (email, name)".into(),
            unique: true,
            primary: false,
        };
        assert_eq!(index_parts(&i), ("email, name".to_string(), "unique btree".to_string()));
    }

    #[test]
    fn checks_lose_their_wrapper() {
        let c = Constraint { name: "c".into(), kind: 'c', definition: "CHECK ((total >= 0))".into() };
        assert_eq!(check_rule(&c), "(total >= 0)");
    }


#[test]
fn format_lowercases_keywords_and_breaks_main_clauses() {
    assert_eq!(
        format_sql("SELECT id, name FROM sales.customers c LEFT JOIN orders o ON o.cid = c.id WHERE name = 'FROM x' AND id > 1 GROUP BY id ORDER BY id LIMIT 5;"),
        "select id, name\nfrom sales.customers c\nleft join orders o on o.cid = c.id\nwhere name = 'FROM x' and id > 1\ngroup by id\norder by id\nlimit 5;"
    );
}

#[test]
fn format_leaves_delete_from_and_function_arguments_alone() {
    assert_eq!(format_sql("DELETE FROM t WHERE id = 1"), "delete from t\nwhere id = 1");
    assert_eq!(format_sql("select extract(year from d) from t"), "select extract(year from d)\nfrom t");
}

#[test]
fn format_separates_statements_with_a_blank_line() {
    assert_eq!(format_sql("select 1; select 2;"), "select 1;\n\nselect 2;");
}
