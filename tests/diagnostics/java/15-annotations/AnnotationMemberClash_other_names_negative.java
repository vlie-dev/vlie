//! tests: J15015 element-names-no-object-method
//! expect: none
//! verdict: javac 25.0.5 accept h=3ffeb6dd210ebbcd
@interface Named {
    int hash();

    String text();
}
