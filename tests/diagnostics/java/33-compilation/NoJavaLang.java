//! tests: J33003 empty-boot-class-path
//! source: 8
//! options: -Xbootclasspath:
//! compilation: J33003 J33005 J33006 J33007
//! verdict: javac 25.0.5 reject h=99ce9282112a3055 compiler.err.no.java.lang@0:0 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
class NoJavaLang {
}
