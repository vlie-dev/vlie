//! tests: J08001 erroneous-operand
//! verdict: javac 27.0.1.1 reject h=21cd80dc1f07915b compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@7:28 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@9:32 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@11:21 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@13:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@15:24 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@17:26 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@19:18
// An operation on an erroneous operand is erroneous too, whatever type its
// operator gives, so nothing around it is reported.
class TypeMismatch_erroneous_operand_negative {
    void run(int count) {
        int joined = "a" + missing;
//                         ^ J06004
        int compared = count < missing;
//                             ^ J06004
        int equal = missing == count;
//                  ^ J06004
        int both = missing && true;
//                 ^ J06004
        int negated = !missing;
//                     ^ J06004
        String sum = 1 + missing;
//                       ^ J06004
        take(1 + missing, "text");
//               ^ J06004
    }

    void take(int count, int price) {}
}
