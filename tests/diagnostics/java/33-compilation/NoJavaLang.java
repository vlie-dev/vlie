//! tests: J33003 empty-boot-class-path
//! source: 8
//! options: -Xbootclasspath:
//! compilation: J33003 J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=e8477a0a7feac897 compiler.err.no.java.lang@0:0 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0
class NoJavaLang {
}
