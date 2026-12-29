//! tests: J11001 receiver-bounds-select-together
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4a8d393d375460a5
// Near miss: a receiver typed by a type variable with two bounds, or by
// an intersection, has the members of every bound (JLS 4.4, 4.9), so a call
// selects once among the methods of the name all of them declare:
// `t.m(1, 2)` selects `B.m(int, int)` beside `A.m(int)`.
class Bounds {
    interface A { void m(int a); }
    interface B { void m(int a, int b); }

    <T extends A & B> void typeVariable(T t) {
        t.m(1, 2);
        t.m(1);
    }

    void intersection(Object o) {
        if (o instanceof A && o instanceof B) {
            ((A & B) o).m(1, 2);
        }
    }
}
