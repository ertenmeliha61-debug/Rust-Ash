use ash_sat::Expression as E;

type Expr = E<&'static str>;

fn v(name: &'static str) -> Expr {
    E::var(name)
}
fn show(expression: &Expr) -> String {
    expression.render(&|v| v.to_string())
}
fn simplified(expression: Expr) -> String {
    show(&expression.simplify())
}

#[test]
fn simplification() {
    let (a, b, c) = (|| v("a"), || v("b"), || v("c"));
    assert_eq!(simplified(a().and(true)), "a");
    assert_eq!(simplified(a().and(false)), "false");
    assert_eq!(simplified(a().or(true)), "true");
    assert_eq!(simplified(a().not().not()), "a");
    assert_eq!(simplified(a().and(a())), "a");
    assert_eq!(simplified(a().and(a().not())), "false");
    assert_eq!(simplified(a().or(a().not())), "true");
    assert_eq!(simplified(a().or(a().and(b()))), "a");
    assert_eq!(simplified(a().and(a().or(b()))), "a");
    assert_eq!(simplified(a().and(a().not().or(b()))), "a and b");
    assert_eq!(simplified(a().or(b()).and(a().or(b().not()))), "a");
    assert_eq!(simplified(a().or(b()).and(a().or(b()).or(c()))), "a or b");
    assert_eq!(simplified(a().nand(b())), "not (a and b)");
    assert_eq!(simplified(a().implied_by(true)), "a");
    // `a` appears in every part, but nothing can be left out.
    let choice = a().not().or(b()).and(a().or(c()));
    assert_eq!(simplified(choice), "(not a or b) and (a or c)");
}

#[test]
fn printing() {
    let expression = v("a").and(v("b").or(E::TRUE.not()));
    assert_eq!(show(&expression), "a and (b or not true)");
    assert_eq!(show(&v("a").and(v("b")).and(v("c"))), "a and b and c");
    assert_eq!(show(&v("a").and(v("b").and(v("c")))), "a and (b and c)");
    assert_eq!(show(&v("a").and(v("b")).or(v("c")).not()), "not ((a and b) or c)");
}

#[test]
fn walking() {
    let expression = v("a").and(v("b").not()).or(v("a"));
    assert_eq!(expression.variables(), vec![&"a", &"b"]);
    let without_b = expression
        .clone()
        .postwalk(&mut |e| if e == v("b") { E::FALSE } else { e })
        .fold_constants();
    assert_eq!(show(&without_b), "a or a");
    let grown = expression.prewalk(&mut |e| if e == v("a") { v("c").or(v("b")) } else { e });
    assert_eq!(show(&grown), "((c or b) and not b) or (c or b)");
    let expanded = v("a").not().expand(&mut |_| v("x").and(v("y")));
    assert_eq!(show(&expanded), "not (x and y)");
}

#[test]
fn partial_evaluation() {
    let expression = v("a").and(v("b")).or(v("c"));
    let known = |values: &'static [(&str, bool)]| {
        move |name: &&str| values.iter().find(|(n, _)| n == name).map(|(_, value)| *value)
    };
    assert_eq!(expression.partial_eval(&known(&[("c", true)])), Some(true));
    assert_eq!(expression.partial_eval(&known(&[("a", false), ("c", false)])), Some(false));
    assert_eq!(expression.partial_eval(&known(&[("a", true), ("c", false)])), None);
}

#[test]
fn normal_form() {
    let expression = v("a").and(v("b")).or(v("c"));
    assert!(!expression.in_cnf());
    let cnf = expression.to_cnf();
    assert!(cnf.in_cnf());
    assert_eq!(show(&cnf), "(a or c) and (b or c)");
    assert!(E::<&str>::TRUE.in_cnf());
    assert!(!v("a").and(true).in_cnf());
}

#[test]
fn cardinality() {
    let all = [v("a"), v("b"), v("c")];
    for bits in 0..8u8 {
        let value = |name: &&str| bits >> (name.as_bytes()[0] - b'a') & 1 == 1;
        let count = bits.count_ones();
        assert_eq!(E::at_most_one(&all).eval(&value), count <= 1);
        assert_eq!(E::exactly_one(&all).eval(&value), count == 1);
        assert_eq!(E::all_or_none(&all).eval(&value), count == 0 || count == 3);
        assert_eq!(v("a").xor(v("b")).eval(&value), value(&"a") != value(&"b"));
        assert_eq!(v("a").iff(v("b")).eval(&value), value(&"a") == value(&"b"));
        assert_eq!(v("a").nor(v("b")).eval(&value), !value(&"a") && !value(&"b"));
    }
    assert_eq!(E::<&str>::at_most_one(&[]), E::TRUE);
    assert_eq!(E::<&str>::exactly_one(&[]), E::FALSE);
}
