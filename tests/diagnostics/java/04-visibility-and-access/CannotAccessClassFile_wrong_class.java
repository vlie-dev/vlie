//! verdict: javac 27.0.1.1 reject h=8e52262cf13c121d compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@10:6
// p/Other.class holds p.Good, so no class file supplies p.Other.
// ===== file: classfiles/p/Other.class =====
cafebabe00000034000a0a000200030700040c000500060100106a6176612f6c
616e672f4f626a6563740100063c696e69743e01000328295607000801000670
2f476f6f64010004436f64650021000700020000000000010001000500060001
00090000001100010001000000052ab70001b1000000000000
// ===== file: Use.java =====
class Use {
    p.Other field;
    //~^ J04005 corrupt-header
}
