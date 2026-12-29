//! release: 25
//! tests: J09001 static-member-through-bound
//! expect: none
//! verdict: javac 25.0.5 accept h=5a485c149822ea32
// A field, a method, a member type and an inherited member of a type
// variable's bound, selected through the variable, of a class's variable, a
// method's variable, a variable bounded by a variable and an interface bound.
import java.io.IOException;
interface Named { static String id() { return "n"; } }
class Base { static int count; static int total() { return count; } }
class Bound extends Base {
    static int sf;
    static int sm(int x) { return x; }
    static void io() throws IOException {}
    static class Member {
        static int d;
        static Base field;
        static int g() { return d; }
        static class Deeper { static int e; }
        enum Color { RED }
    }
}
class Holder<T extends Bound, U extends T> {
    int fromClass() throws IOException {
        T.io();
        return T.sf + T.sm(1) + T.count + T.total() + T.Member.d + T.Member.g();
    }
    Object throughMemberType() {
        int a = T.Member.Deeper.e + T.Member.Color.RED.ordinal();
        T.Member.Color.values();
        T.Member.Color.valueOf("RED").name();
        return T.Member.field.toString();
    }
    int fromBoundedVar() { return U.sf + U.sm(2) + U.total(); }
    <V extends Bound> int fromMethod() { return V.sf + V.sm(3) + V.Member.g(); }
    <V extends Named> String fromInterface() { return V.id(); }
}
// Below the member type a selection is an ordinary one, so a private member of
// a class in the same top-level class stays accessible.
class Top {
    static class Outer { static class Member { private static int hidden; } }
    static class Holder<T extends Outer> {
        int hidden() { return T.Member.hidden; }
    }
}
