//! tests: J15015 element-names-no-object-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3ffeb6dd210ebbcd
@interface Named {
    int hash();

    String text();
}
