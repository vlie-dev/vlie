//! verdict: javac 27.0.1.1 reject h=0c3808e8e1ca1b30 compiler.err.cant.access(compiler.misc.bad.source.file.header,-)@0:0 compiler.err.unnamed.pkg.not.allowed.named.modules@3:1 compiler.err.expected.module@3:6
// ===== file: com.example/module-info.java =====
open com.example
//   ^^^ J01027 open-incomplete-name
