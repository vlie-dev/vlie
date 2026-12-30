//! tests: J24001 initializer-scope-exemptions
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2830ef2858980024
class C {
    static int earlier = 1;
    int instance = later;
    static int assigned = (later = 3);
    static int qualified = C.later;
    static {
        int later = 0;
        int read = later;
        int previous = earlier;
    }
    static int later = 2;
}
