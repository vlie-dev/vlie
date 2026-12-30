//! tests: J06007 missing-member-type-in-declaration
//! verdict: javac 27.0.1.1 reject h=04a6c52d7575c033 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@10:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:8 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@13:45
import java.util.Map;

class Base {
    static class Nested {}
}

class Holder extends Base {
    Base.Missing field;
//       ^^^^^^^ J06007 missing-member-type-in-declaration

    Map.Missing<String> method(Holder.Nested.Missing.Deep value) { return null; }
//      ^^^^^^^ J06007 missing-member-type-in-declaration
//                                           ^^^^^^^ J06007 missing-member-type-in-declaration

    Map.Entry<String, Holder.Nested> known;
}
