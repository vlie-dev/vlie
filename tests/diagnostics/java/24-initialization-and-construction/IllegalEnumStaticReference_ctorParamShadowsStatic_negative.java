//! tests: J24013 enum-ctor-param-shadows-static-field
//! expect: none
//! verdict: javac 25.0.5 accept h=12884437972f8b51
enum MachO {
    A(1);
    private static int size = 4;
    final int value;
    MachO(int size) {
        this.value = size;
    }
}
