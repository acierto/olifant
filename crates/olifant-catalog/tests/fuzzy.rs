use olifant_catalog::fuzzy::score;

#[test]
fn usrord_matches_user_orders() {
    assert!(score("usrord", "user_orders").is_some());
}

#[test]
fn letters_must_appear_in_order() {
    assert!(score("dro", "orders").is_none());
    assert!(score("xyz", "orders").is_none());
}

#[test]
fn case_is_ignored() {
    assert!(score("CUST", "customers").is_some());
    assert!(score("cust", "Customers").is_some());
}

#[test]
fn better_matches_rank_higher() {
    let exact_prefix = score("cust", "customers").unwrap();
    let scattered = score("cust", "c_u_s_t_extra_long").unwrap();
    assert!(exact_prefix > scattered);
    let short = score("ord", "orders").unwrap();
    let long = score("ord", "orders_archive_2020").unwrap();
    assert!(short > long);
}

#[test]
fn empty_query_matches_everything() {
    assert_eq!(score("", "anything"), Some(0));
}
