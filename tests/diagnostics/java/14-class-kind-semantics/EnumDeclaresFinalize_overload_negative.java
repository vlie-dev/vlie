//! tests: J14022 finalize-overload-and-class-finalize
//! expect: none
//! verdict: javac 25.0.5 accept h=ac4223afdba80e83
enum Resource {
    ONE;

    void finalize(int code) {}
}

class Holder {
    @SuppressWarnings("removal")
    protected void finalize() {}
}
