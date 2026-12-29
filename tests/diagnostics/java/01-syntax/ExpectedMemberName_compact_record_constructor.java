//! tests: J01019 compact-record-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1828a96934a436f
record Range(int low, int high) {
    Range {
        if (low > high) throw new IllegalArgumentException();
    }
}
