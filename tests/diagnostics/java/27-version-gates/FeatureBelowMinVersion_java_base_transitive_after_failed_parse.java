//! release: 21
//! tests: J27014 java-base-transitive-after-failed-parse
//! verdict: javac 27.0.1.1 reject h=893f31ccda019165 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.java.base.transitive,-)@8:5 compiler.err.expected@10:13 compiler.err.module.not.found@10:14
// ===== file: module-info.java =====
// javac checks `requires transitive java.base` while it attributes the
// module, which it never does once the parse failed.
module m {
    requires transitive java.base;
//~^ J27014
    requires ;
//          ^ J01006
}
