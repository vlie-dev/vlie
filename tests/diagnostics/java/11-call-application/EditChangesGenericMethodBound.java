//! tests: J11011 explicit-type-arguments-within-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e751dd6f33603912
// ===== file: Bounds.java =====
class Bounds {
    static <T extends Number> T id(T value) {
        return value;
    }
}
// ===== file: Use.java =====
class Use {
    Integer use() {
        return Bounds.<Integer>id(1);
    }
}
// ===== after edit: Bounds.java =====
class Bounds {
    static <T extends CharSequence> T id(T value) {
        return value;
    }
}
