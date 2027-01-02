//! tests: J25027 second-requires-of-java-base
//! varies: the repetition of `requires java.base` is `static`.
//! verdict: javac 27.0.1.1 reject h=c1d2812d70520d5d compiler.err.duplicate.requires@7:25
// ===== file: m/module-info.java =====
module m {
    requires java.base;
    requires static java.base;
    //~^ J25003 same-module-twice
}
