//! tests: J01106 unnamed-local-with-brackets
//! verdict: javac 27.0.1.1 reject h=60373366f64795c9 compiler.err.use.of.underscore.not.allowed.with.brackets@5:15
class Grids {
    void build() {
        int[] _[] = new int[][] {new int[] {1}};
//            ^ J01106 unnamed-local-with-brackets
    }
}
