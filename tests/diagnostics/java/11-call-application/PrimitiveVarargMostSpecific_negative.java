//! tests: J11006 primitive-vararg-most-specific
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6a3a18b98017c147
// JLS 15.12.2.5 compares two variable-arity candidates through their
// *expanded* signatures, where the trailing slot holds the element type:
// `ofAll(byte...)` is more specific than `ofAll(short...)` for byte
// arguments because `byte` widens to `short`, even though `byte[]` is not a
// `short[]`. vavr's primitive `ofAll` overload family is the real-world
// shape.
public class PrimitiveVarargMostSpecific_negative {
    static void ofAll(byte... elements) {}
    static void ofAll(short... elements) {}
    static void ofAll(char... elements) {}
    static void ofAll(int... elements) {}
    static void ofAll(long... elements) {}
    static void ofAll(float... elements) {}
    static void ofAll(double... elements) {}
    void call() {
        ofAll((byte) 1, (byte) 2, (byte) 3);
        ofAll('a', 'b', 'c');
        ofAll(1, 2, 3);
        ofAll(1f, 2f, 3f);
    }
}
