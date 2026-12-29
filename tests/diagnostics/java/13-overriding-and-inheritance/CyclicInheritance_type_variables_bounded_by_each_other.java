//! tests: J13001 type-variables-bounded-by-each-other
//! verdict: javac 27.0.1.1 reject h=568a7b48ae2c07ce compiler.err.cyclic.inheritance@6:14
// A type variable that is its own bound through another one is an error at its
// declaration alone (JLS 4.4). Neither it nor its captures have a known bound,
// so reading a member of one or assigning one reports nothing more.
class Cyclic<A extends B, B extends A> {
          // ^ J13001 type-variables-bounded-by-each-other
    A value;

    void own() {
        value.member();
        String text = value;
    }
}

class Use {
    void read(Cyclic<?, ?> cyclic) {
        cyclic.value.member();
        String text = cyclic.value;
        var inferred = cyclic.value;
        inferred.member();
    }
}
