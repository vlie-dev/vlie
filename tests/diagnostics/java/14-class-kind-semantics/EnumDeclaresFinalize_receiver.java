//! verdict: javac 27.0.1.1 reject h=6012ad631280204f compiler.err.enum.no.finalize@5:20
// A receiver parameter does not distinguish an enum finalizer.
enum E {
    ONE;
    protected void finalize(E this) {}
//~^ J14022 explicit-receiver-finalizer
}
