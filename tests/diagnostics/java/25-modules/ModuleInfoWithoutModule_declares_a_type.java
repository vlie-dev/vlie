//! tests: J25044 descriptor-with-a-type
//! verdict: javac 25.0.5 reject h=67d0b2febb239613 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@0:0 compiler.err.expected.module@4:1
// ===== file: m1x/module-info.java =====
class A {}
//~^ J25044 descriptor-with-a-type
