//! release: 25
//! verdict: javac 25.0.5 reject h=88818a576712d99a compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:37 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:38 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:40 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:42 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:30
// No casting conversion joins `boolean` and a numeric primitive type in
// either direction (JLS 5.5), whether the operand is a variable or a
// literal; numeric primitive types cast to one another.
class InconvertibleCastPrimitive {
    void casts(int i, long l, boolean flag) {
        boolean fromInt = (boolean) 1; //~ J08007 boolean-and-numeric-primitive
        boolean fromLong = (boolean) 1L; //~ J08007 boolean-and-numeric-primitive
        boolean fromDouble = (boolean) 2.0; //~ J08007 boolean-and-numeric-primitive
        boolean fromVariable = (boolean) i; //~ J08007 boolean-and-numeric-primitive
        int toInt = (int) flag; //~ J08007 boolean-and-numeric-primitive
        int fromTrue = (int) true; //~ J08007 boolean-and-numeric-primitive
    }

    void nearMisses(int i, long l, char c, boolean flag) {
        byte b = (byte) 300;
        char fromLong = (char) l;
        long fromFloat = (long) 1.5f;
        double fromChar = (double) c;
        int fromChars = (int) 'x';
        boolean same = (boolean) flag;
        boolean literal = (boolean) false;
    }
}
