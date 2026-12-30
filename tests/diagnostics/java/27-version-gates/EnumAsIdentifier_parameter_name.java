//! tests: J27021 enum-as-parameter-name
//! verdict: javac 27.0.1.1 reject h=527086d8822d6aff compiler.err.enum.as.identifier@4:19
class Kinds {
    void take(int enum) {}
//                ^^^^ J27021 enum-as-parameter-name
}
