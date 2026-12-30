//! tests: J06009 a-constant-the-field-type-allows
//! expect: none
//! verdict: javac 27.0.1.1 accept h=12c6ffa2a94f9a05
// ===== file: classfiles/IntConstant.class =====
cafebabe00000033000901000b496e74436f6e7374616e740700010100106a61
76612f6c616e672f4f626a656374070003010004746573740100014901000d43
6f6e7374616e7456616c75650300000005060100020004000000010019000500
060001000700000002000800000000
// ===== file: Use.java =====
class Use {
    IntConstant field;
    int read() {
        return IntConstant.test;
    }
}
