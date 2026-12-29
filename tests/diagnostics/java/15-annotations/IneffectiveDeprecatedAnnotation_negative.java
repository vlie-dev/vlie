//! tests: J15017 deprecated-on-member
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=c4fe07e1317c5281
class Holder {
    @Deprecated int field;
    @Deprecated void run(int p) {}
}
