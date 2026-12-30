//! verdict: javac 27.0.1.1 reject h=ab5a07c2424b5a74 compiler.err.annotation.missing.default.value@3:1
@interface Meta { String id(); String owner(); }
@Meta(id = "x") class C {}
//~^ J15003 one-of-two-required-supplied
