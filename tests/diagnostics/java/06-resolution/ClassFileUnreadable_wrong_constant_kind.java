//! tests: J06009 constant-of-another-kind-than-the-field
//! verdict: javac 27.0.1.1 reject h=2629e377559e9718 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@10:5
// ===== file: classfiles/IntStringConstant.class =====
cafebabe00000033000a010011496e74537472696e67436f6e7374616e740700
010100106a6176612f6c616e672f4f626a656374070003010004746573740100
014901000d436f6e7374616e7456616c75650100047465787408000806010002
0004000000010019000500060001000700000002000900000000
// ===== file: Use.java =====
class Use {
    IntStringConstant field;
    //~^ J06009 constant-of-another-kind-than-the-field
}
