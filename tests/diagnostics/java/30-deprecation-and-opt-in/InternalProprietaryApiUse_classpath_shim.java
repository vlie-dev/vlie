//! tests: J30003 package-proprietary-without-modules
//! source: 8
//! compilation: J33005 J33006 J33007 J33008
//! verdict: javac 27.0.1.1 accept h=31df1e2f386af822 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.source.no.bootclasspath(compiler.misc.source.no.bootclasspath.with.target,-)@0:0 compiler.warn.sun.proprietary@15:13
// javac --release 8 -g:none: package sun.misc; public class Shim {}
// ===== file: classfiles/sun/misc/Shim.class =====
cafebabe00000034000a0a000200030700040c000500060100106a617661
2f6c616e672f4f626a6563740100063c696e69743e010003282956070008
01000d73756e2f6d6973632f5368696d010004436f646500210007000200
0000000001000100050006000100090000001100010001000000052ab700
01b1000000000000
// ===== file: Use.java =====
class Use {
    sun.misc.Shim shim;
    sun.misc.Unsafe unsafe;
    //~^ J30003 package-proprietary-without-modules
}
