//! tests: J08013 initializer-for-an-array
//! expect: none
//! verdict: javac 25.0.5 accept h=63025502244f83e9
class Grid {
    int[] row = { 1, 2 };
    int[][] cells = { { 1 }, {} };
    Object[] mixed = { "a", 1 };

    void build() {
        long[] wide = { -1 };
        String[][] names = { { "a" } };
    }
}
