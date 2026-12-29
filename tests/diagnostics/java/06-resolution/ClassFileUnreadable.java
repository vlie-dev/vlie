//! tests: J06009 constant-on-a-class-typed-field
//! verdict: javac 27.0.1.1 reject h=93206c26f556e98a compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@11:37
// ===== file: classfiles/ObjectConstant.class =====
cafebabe00000033000901000e4f626a656374436f6e7374616e740700010100
106a6176612f6c616e672f4f626a656374070003010004746573740100124c6a
6176612f6c616e672f4f626a6563743b01000d436f6e7374616e7456616c7565
0800070601000200040000000100190005000600010007000000020008000000
00
// ===== file: Use.java =====
class Use {
    private static final String C = ObjectConstant.test;
    //~^ J06009 constant-on-a-class-typed-field
}
