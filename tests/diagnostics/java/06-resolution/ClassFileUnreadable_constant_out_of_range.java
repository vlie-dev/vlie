//! tests: J06009 int-constant-out-of-the-field-type-range
//! verdict: javac 27.0.1.1 reject h=80d9e1b0adf41815 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@11:16
// ===== file: classfiles/ByteOutOfRange.class =====
cafebabe00000033000901000e427974654f75744f6652616e67650700010100
106a6176612f6c616e672f4f626a656374070003010004746573740100014201
000d436f6e7374616e7456616c756503000000c8060100020004000000010019
000500060001000700000002000800000000
// ===== file: Use.java =====
class Use {
    int read() {
        return ByteOutOfRange.test;
        //~^ J06009 int-constant-out-of-the-field-type-range
    }
}
