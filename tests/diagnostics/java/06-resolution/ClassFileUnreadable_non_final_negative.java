//! tests: J06009 a-constant-on-a-field-that-is-not-final
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3031aadd7ede2f75
// ===== file: classfiles/NonFinalObjectConstant.class =====
cafebabe0000003300090100164e6f6e46696e616c4f626a656374436f6e7374
616e740700010100106a6176612f6c616e672f4f626a65637407000301000474
6573740100124c6a6176612f6c616e672f4f626a6563743b01000d436f6e7374
616e7456616c7565080007060100020004000000010009000500060001000700
000002000800000000
// ===== file: Use.java =====
class Use {
    Object read() {
        return NonFinalObjectConstant.test;
    }
}
