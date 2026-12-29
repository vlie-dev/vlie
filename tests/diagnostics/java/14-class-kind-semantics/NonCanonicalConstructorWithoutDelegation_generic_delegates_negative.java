//! tests: J14026 non-canonical-constructor-delegates
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c9146cd43eef6e60
record Bounded<T extends Number, U extends T>(U[] values) {
    Bounded(U[] values) {
        this.values = values;
    }

    Bounded(Integer[] values) {
        this((U[]) null);
    }
}
