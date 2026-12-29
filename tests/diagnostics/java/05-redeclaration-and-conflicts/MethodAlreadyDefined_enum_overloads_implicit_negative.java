//! tests: J05007 enum-overloads-implicit-value-of
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9fc3d8a3a1530838
enum Version {
    V1, V2;

    public static Version valueOf(double v) {
        return v < 2 ? V1 : V2;
    }

    public static Version[] values(int from) {
        return values();
    }
}
