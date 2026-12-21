//! tests: J27016 restricted-name-as-a-variable
//! expect: none
//! release: 15
//! verdict: javac 25.0.5 accept h=985c576ca829c258
class Names {
    int record;
    String sealed = "sealed";

    void permits() {}
}
