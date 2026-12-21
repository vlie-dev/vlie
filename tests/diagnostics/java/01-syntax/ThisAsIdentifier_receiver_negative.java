//! tests: J01099 receiver-parameter
//! expect: none
//! verdict: javac 25.0.5 accept h=f4e771ef3b3489ff
// `this` names a receiver parameter, the one place it is a name (JLS 8.4).
class Receivers {
    void run(Receivers this) {}
}
