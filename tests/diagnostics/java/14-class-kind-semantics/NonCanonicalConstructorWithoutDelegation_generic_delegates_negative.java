//! verdict: javac 25.0.5 accept h=c9146cd43eef6e60
//! tests: J14026 non-canonical-constructor-delegates
//! expect: none
record Bounded<T extends Number, U extends T>(U[] values) {
    Bounded(U[] values) {
        this.values = values;
    }

    Bounded(Integer[] values) {
        this((U[]) null);
    }
}
