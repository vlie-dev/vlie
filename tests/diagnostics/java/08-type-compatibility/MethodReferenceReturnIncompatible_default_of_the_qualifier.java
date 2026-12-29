//! verdict: javac 27.0.1.1 reject h=f71270383a32aaa1 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.mref,-)@15:41
import java.util.function.Function;

interface Sym {}
interface ClassSym extends Sym {}
interface Mirror {
    default Sym getSymbol() { return null; }
}
interface ClassType extends Mirror {
    ClassSym getSymbol();
}

class Symbols {
    // The qualifier's own default is its member, whatever a subtype redeclares.
    Function<Mirror, ClassSym> symbol = Mirror::getSymbol;
    //~^ J08027 default-of-the-qualifier-returns-the-supertype
}
