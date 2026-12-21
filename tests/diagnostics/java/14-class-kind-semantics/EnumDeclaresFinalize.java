//! verdict: javac 25.0.5 reject h=5020f237cd70c675 compiler.err.enum.no.finalize@5:20
enum Resource {
    ONE;

    protected void finalize() {}
//                 ^ J14022 enum-overrides-finalize
}
