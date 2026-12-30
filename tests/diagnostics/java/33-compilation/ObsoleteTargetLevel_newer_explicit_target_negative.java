//! tests: J33006 newer-explicit-target
//! source: 8
//! options: -target 17
//! compilation: J33005 J33007 J33008
//! verdict: javac 27.0.1.1 accept h=aab440b180a17c90 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0
class ObsoleteTargetLevel {
}
