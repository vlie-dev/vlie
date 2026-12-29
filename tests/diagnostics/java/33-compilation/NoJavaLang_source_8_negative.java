//! tests: J33003 source-8-without-a-boot-class-path
//! source: 8
//! compilation: J33005 J33006 J33007 J33008
//! verdict: javac 27.0.1.1 accept h=4f69b2fe412108bf compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0
class NoJavaLangPlatform {
    String s = "platform classes";
}
