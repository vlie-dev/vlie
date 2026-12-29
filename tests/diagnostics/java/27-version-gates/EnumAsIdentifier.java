//! tests: J27021 enum-as-field-name
//! verdict: javac 27.0.1.1 reject h=8b457483918088c0 compiler.err.enum.as.identifier@4:9
class Kinds {
    int enum;
//      ^^^^ J27021 enum-as-field-name
}
