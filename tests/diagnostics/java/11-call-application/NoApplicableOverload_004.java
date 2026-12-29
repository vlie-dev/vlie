//! verdict: javac 27.0.1.1 reject h=98f526b7c79d40cb compiler.err.cant.apply.symbols(-,kindname.constructor)@4:11 compiler.err.cant.apply.symbols(-,kindname.method)@7:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:26 compiler.err.cant.apply.symbols(-,kindname.method)@11:13
class U {
    U(int a) {}
    U() { this(1, 2); }
//        ^^^^^^^^^^ J11002 constructor-delegation-rejects-arguments
    void f() {
        Math.max(1);
//          ^^^^^^^ J11002 classpath-overloads-reject-arity
        Integer.parseInt(1);
//                       ^ J11003 only-overload-of-the-arity
        Math.abs("x");
//          ^^^^^^^^^ J11002 classpath-overloads-reject-argument
    }
}
