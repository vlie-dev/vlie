//! verdict: javac 27.0.1.1 reject h=ad35cb8556e8ac39 compiler.err.qualified.new.of.static.class@12:25 compiler.err.qualified.new.of.static.class@14:16
// A member class of a local class declared `static`, or a member record, is
// no inner class, so a qualified creation of it has no enclosing instance to
// take (JLS 15.9.1).
class Holder {
    static Object create() {
        class Outer {
            static class Nested {}

            record Pair(int a) {}
        }
        Object nested = new Outer().new Nested();
//                      ^^^^^^^^^^^^^^^^^^^^^^^^ J07004 static-member-class
        return new Outer().new Pair(1);
//             ^^^^^^^^^^^^^^^^^^^^^^^ J07004 implicitly-static-record
    }
}
