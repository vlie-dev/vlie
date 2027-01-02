// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every phase's counted work on one method body grows linearly with the
//! body (REQ-8530).
//!
//! Each shape is a statement that generated parsers and other machine-written
//! code repeat: sequential locals, locals initialized by calls, long `if` and
//! `switch` chains, single and nested labeled loops, generic calls,
//! `try`/`catch`, try-with-resources, lambdas, lambdas writing an outer
//! `var`, lambdas with an implicit parameter or a receiver, nested lambdas
//! that read an outer one's implicit parameter, local functions,
//! member accesses on typed locals, pattern bindings beside sequential
//! locals, definite assignment, the properties of a Kotlin class, and the
//! links of one Kotlin safe-call chain. A body of `n` and one of `2n`
//! such statements are each analyzed in a fresh database, and every work
//! counter on the doubled body must stay within twice its count on the body
//! plus a quarter, for a lookup that costs the logarithm of the body, and a
//! fixed slack. A pass that repeats work over the whole body for each
//! statement grows fourfold and fails here.
//!
//! The counters are process-wide, so this file holds a single test and runs
//! as its own binary. The databases hold no JDK or Kotlin standard library,
//! so the counts don't depend on the machine.

use vlie_test_support as _;

use std::fmt::Write as _;

use vlie_core::Language;
use vlie_runtime::counters::WorkCount;
use vlie_test_mocks::TestDb;

/// The statement count of the smaller body.
const SMALL: usize = 100;

/// The work the doubled body may add beyond twice the smaller body's: a
/// quarter for a lookup whose cost is logarithmic in the body, and a fixed
/// slack for work done once per body.
fn bound(small: u64) -> u64 {
    2 * small + small / 4 + 32
}

/// The language a shape is written in.
#[derive(Copy, Clone, Debug)]
enum Lang {
    Java,
    Kotlin,
}

/// A statement shape, written for statement `i` of a body.
struct Shape {
    language: Lang,
    name: &'static str,
    statement: fn(usize) -> String,
    /// Statements the body starts with, once.
    prelude: &'static str,
    /// The javac lint category the shape's check needs on.
    lint: Option<&'static str>,
}

/// A shape of `statement` with no prelude and no lint.
const fn shape(language: Lang, name: &'static str, statement: fn(usize) -> String) -> Shape {
    Shape {
        language,
        name,
        statement,
        prelude: "",
        lint: None,
    }
}

const SHAPES: &[Shape] = &[
    shape(Lang::Java, "locals", |i| {
        format!("int v{i} = {i}; s += v{i};")
    }),
    shape(Lang::Java, "if chain", |i| {
        format!("if (s == {i}) {{ s = s + {i}; }} else {{ t = {i}; }}")
    }),
    shape(Lang::Java, "switch", |i| {
        format!("case {i}: s = {i}; t = s + 1; break;")
    }),
    shape(Lang::Java, "token switch", |i| {
        format!(
            "switch ((jj_ntk == -1) ? jj_ntk() : jj_ntk) {{ case {i}: jj_consume_token({i}); break; \
                 default: jj_la1[{i}] = jj_gen; jj_consume_token(-1); return; }}"
        )
    }),
    shape(Lang::Java, "labeled loops", |i| {
        format!("L{i}: while (s < {i}) {{ if (t > {i}) break L{i}; s++; }}")
    }),
    shape(Lang::Java, "generic calls", |i| {
        format!("b = b.map(x -> x).with(b.get()); use(b, {i});")
    }),
    shape(Lang::Java, "try catch", |i| {
        format!("try {{ s = f({i}); }} catch (IllegalStateException e{i}) {{ t = {i}; }}")
    }),
    shape(Lang::Java, "lambdas", |i| {
        format!("Task r{i} = () -> {{ int a = {i}; }};")
    }),
    shape(Lang::Java, "lambdas with loops", |i| {
        format!("Task r{i} = () -> {{ int k = 0; while (k < {i}) k++; }};")
    }),
    shape(Lang::Java, "definite assignment", |i| {
        format!("int w{i}; if (s > {i}) w{i} = 1; else w{i} = 2; s += w{i};")
    }),
    shape(Lang::Kotlin, "locals", |i| {
        format!("val v{i} = {i}; s += v{i}")
    }),
    shape(Lang::Kotlin, "if chain", |i| {
        format!("if (s == {i}) {{ s = s + {i} }} else {{ t = {i} }}")
    }),
    shape(Lang::Kotlin, "when", |i| {
        format!("{i} -> {{ s = {i}; t = s + 1 }}")
    }),
    shape(Lang::Kotlin, "labeled loops", |i| {
        format!("l{i}@ while (s < {i}) {{ if (t > {i}) break@l{i}; s++ }}")
    }),
    shape(Lang::Kotlin, "lambdas", |i| {
        format!("val r{i} = {{ x: Int -> x + {i} }}")
    }),
    shape(Lang::Kotlin, "try catch", |i| {
        format!("try {{ s = f({i}) }} catch (e{i}: IllegalStateException) {{ t = {i} }}")
    }),
    shape(Lang::Kotlin, "definite assignment", |i| {
        format!("val w{i}: Int; if (s > {i}) w{i} = 1 else w{i} = 2; s += w{i}")
    }),
    shape(Lang::Java, "local calls", |i| format!("int r{i} = g({i});")),
    Shape {
        prelude: "Object o = b; if (o instanceof Box<?> p) { s = 1; }\n",
        ..shape(Lang::Java, "pattern beside locals", |i| {
            format!("int v{i} = {i}; s += v{i};")
        })
    },
    shape(Lang::Java, "nested labeled loops", |i| {
        format!(
            "O{i}: for (int a = 0; a < {i}; a++) {{ I{i}: while (t < a) {{ \
             if (s > a) break O{i}; if (t > {i}) continue I{i}; t++; }} }}"
        )
    }),
    Shape {
        lint: Some("try"),
        ..shape(Lang::Java, "try resources", |i| {
            format!("try (Res r{i} = new Res()) {{ s = {i}; }}")
        })
    },
    shape(Lang::Kotlin, "local calls", |i| {
        format!("val r{i} = g({i})")
    }),
    shape(Lang::Kotlin, "member access", |i| {
        format!("val x{i}: P = P({i}); s += x{i}.length")
    }),
    shape(Lang::Kotlin, "captured writes", |i| {
        format!("val v{i} = {i}; val r{i} = {{ s += v{i} }}")
    }),
    shape(Lang::Kotlin, "nested labeled loops", |i| {
        format!(
            "o{i}@ while (s < {i}) {{ i{i}@ while (t < s) {{ \
             if (t > {i}) break@o{i}; if (s > t) continue@i{i}; t++ }}; s++ }}"
        )
    }),
    shape(Lang::Kotlin, "generic calls", |i| {
        format!("b = b.map {{ x -> x }}.with(b.get()); use(b, {i})")
    }),
    shape(Lang::Kotlin, "implicit parameters", |i| {
        format!("val v{i} = {i}; s += each {{ it + v{i} }}")
    }),
    shape(Lang::Kotlin, "receiver lambdas", |i| {
        format!("val v{i} = {i}; build {{ add(v{i}) }}")
    }),
    // One receiver lambda around the whole body, whose statements all look
    // for it.
    shape(Lang::Kotlin, "receiver lambda body", |i| {
        format!("val v{i} = {i}; add(v{i})")
    }),
    shape(Lang::Kotlin, "local functions", |i| {
        // An expression-bodied local function consumes its first `;`.
        format!("fun h{i}(x: Int): Int = x;\ns += h{i}({i})")
    }),
    Shape {
        prelude: "var q: P? = P(1)\n",
        ..shape(Lang::Kotlin, "captured smart casts", |i| {
            format!("if (q != null) s += q.length; val r{i} = {{ q = null }}")
        })
    },
    Shape {
        prelude: "var q: P? = P(1)\n",
        ..shape(Lang::Kotlin, "object writes", |i| {
            format!("val o{i} = object : Job {{ override fun run() {{ q = null }} }}")
        })
    },
    Shape {
        prelude: "var q: P? = P(1)\n",
        ..shape(Lang::Kotlin, "local class writes", |i| {
            format!("class C{i} {{ fun write() {{ q = null }} }}")
        })
    },
    // No candidate takes the arguments, whose types come from the local.
    shape(Lang::Kotlin, "inapplicable calls", |i| {
        format!("val v{i} = g({i}); use(v{i}, v{i})")
    }),
    // Each lambda stands in the one before it, takes no parameter and reads
    // the one around them all.
    shape(Lang::Kotlin, "nested implicit parameters", |i| {
        format!("val v{i} = it + {i}; later {{")
    }),
    // The statements are members of one class, whose initialization is a body
    // that reads each property it gives a value.
    shape(Lang::Kotlin, "class initialization", |i| {
        format!("val p{i}: Int = {i}; init {{ t = p{i} }}")
    }),
    // The statements are links of one chain, whose selectors each hold the
    // chain before them.
    Shape {
        prelude: "val c: Link? = null; c\n",
        ..shape(Lang::Kotlin, "safe-call chain", |_| {
            "?.step(c.id)".to_string()
        })
    },
    Shape {
        prelude: "val c: Link? = null; c\n",
        ..shape(Lang::Kotlin, "safe property chain", |_| {
            "?.next".to_string()
        })
    },
];

/// The file holding `shape`'s body of `n` statements.
fn source(shape: &Shape, n: usize) -> String {
    let body: String = std::iter::once(shape.prelude.to_string())
        .chain((0..n).map(|i| (shape.statement)(i) + "\n"))
        .collect();
    match shape.language {
        Lang::Java => {
            let body = if shape.name == "switch" {
                format!("switch (s) {{\n{body}}}\n")
            } else {
                body
            };
            format!(
                "class IllegalStateException extends RuntimeException {{}}\n\
                 class Res implements AutoCloseable {{ public void close() {{}} }}\n\
                 interface Task {{ void run(); }}\n\
                 interface Fn<T, U> {{ U apply(T t); }}\n\
                 class Box<T> {{ T get() {{ return null; }} <U> Box<U> map(Fn<T, U> f) {{ return null; }} \
                 Box<T> with(T t) {{ return this; }} }}\n\
                 class A {{ int jj_ntk; int jj_gen; int[] jj_la1 = new int[{n}]; int jj_ntk() {{ return 0; }} \
                 void jj_consume_token(int k) {{}} int f(int x) {{ return x; }} int g(int x) {{ return x; }} \
                 void use(Box<Integer> b, int i) {{}}\n\
                 void m(Box<Integer> b) {{ int s = 0; int t = 0;\n{body}}} }}\n"
            )
        }
        Lang::Kotlin => {
            if shape.name == "class initialization" {
                return format!("class C {{ var t = 0\n{body}}}\n");
            }
            let body = match shape.name {
                "when" => format!("when (s) {{\n{body}else -> {{}}\n}}\n"),
                "receiver lambda body" => format!("build {{\n{body}}}\n"),
                "nested implicit parameters" => {
                    format!("each {{\n{body}{}\nit }}\n", "}".repeat(n))
                }
                _ => body,
            };
            format!(
                "class IllegalStateException : RuntimeException()\n\
                 class P(val length: Int)\n\
                 class Link(val next: Link?, val id: Int) {{ fun step(i: Int): Link? = next }}\n\
                 class Box<T> {{ fun get(): T? = null; fun <U> map(f: (T) -> U): Box<U> = Box(); \
                 fun with(t: T?): Box<T> = this }}\n\
                 fun use(b: Box<Int>, i: Int) {{}}\n\
                 fun f(x: Int): Int = x\n\
                 fun g(x: Int): Int = x\n\
                 class Sink {{ fun add(x: Int) {{}} }}\n\
                 interface Job {{ fun run() }}\n\
                 fun build(f: Sink.() -> Unit) {{}}\n\
                 fun each(f: (Int) -> Int): Int = f(1)\n\
                 fun later(f: () -> Unit) {{}}\n\
                 fun m() {{ var s = 0; var t = 0; var b: Box<Int> = Box()\n{body}}}\n"
            )
        }
    }
}

/// The work counted analyzing `shape`'s body of `n` statements in a fresh
/// database.
fn work(shape: &Shape, n: usize) -> Vec<WorkCount> {
    let mut db = TestDb::new();
    let (path, language) = match shape.language {
        Lang::Java => ("A.java", Language::Java),
        Lang::Kotlin => ("A.kt", Language::Kotlin),
    };
    let (file, _) = db.add_file_at(path, &source(shape, n), language);
    if let Some(lint) = shape.lint {
        let javac = vlie_salsa::JavacOptions::parse(&[format!("-Xlint:{lint}")]);
        let options = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            Default::default(),
            Default::default(),
            std::sync::Arc::new(javac),
            Default::default(),
            std::sync::Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
    }
    db.seal_workspace();
    let syntax = vlie_parse_queries::queries::syntax_diagnostics(db.db(), file);
    assert!(
        syntax.is_empty(),
        "{:?} {}: the body doesn't parse: {syntax:?}",
        shape.language,
        shape.name
    );
    let before = vlie_analysis::counters::work_counts();
    vlie_analysis::all_diagnostics(db.db(), file);
    vlie_runtime::counters::delta(&before, &vlie_analysis::counters::work_counts())
}

#[test]
fn doubling_a_body_at_most_doubles_its_counted_work() {
    let mut failures = String::new();
    for shape in SHAPES {
        let small = work(shape, SMALL);
        let large = work(shape, 2 * SMALL);
        let lowered = |counts: &[WorkCount]| {
            counts
                .iter()
                .find(|count| count.name == "exprs_lowered")
                .unwrap()
                .value
        };
        assert!(
            lowered(&large) > lowered(&small) + SMALL as u64,
            "{:?} {}: the doubled body lowers no more expressions",
            shape.language,
            shape.name
        );
        for (small, large) in small.iter().zip(&large) {
            if large.value > bound(small.value) {
                writeln!(
                    failures,
                    "{:?} {}: {} {} grew from {} to {}",
                    shape.language,
                    shape.name,
                    small.phase.name(),
                    small.name,
                    small.value,
                    large.value
                )
                .unwrap();
            }
        }
    }
    assert!(failures.is_empty(), "work grew super-linearly:\n{failures}");
}
