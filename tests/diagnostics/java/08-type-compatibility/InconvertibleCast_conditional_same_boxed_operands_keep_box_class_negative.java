//! expect: none
//! tests: J08007 conditional-same-boxed-operands-keep-box-class
//! verdict: javac 27.0.1.1 accept h=4c043dfd1114790d
// A conditional whose operands are the same wrapper class has that wrapper
// type (JLS 15.25 Tables A and B), so casting it to a type variable is legal.
class Cond {
    static <T> T c2(Boolean b) { return (T) (b == null ? Boolean.FALSE : b); }
    static <T> T c5(Integer b) { return (T) (b == null ? Integer.valueOf(0) : b); }
    static <T> T c4(Boolean b, boolean f) { return (T) (f ? Boolean.FALSE : Boolean.TRUE); }
}
