//! tests: J08027 reference-to-an-abstract-redeclaration-of-a-default
//! tests: J08001 reference-to-an-abstract-redeclaration-of-a-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c99c41205cce5924
import java.util.List;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

interface Sym {}
interface ClassSym extends Sym {}
interface Mirror {
    default Sym getSymbol() { return null; }
}
interface ClassType extends Mirror {
    ClassSym getSymbol();
}

class Symbols {
    Function<ClassType, ClassSym> symbol = ClassType::getSymbol;

    List<ClassSym> all(Stream<ClassType> types) {
        return types.map(ClassType::getSymbol).collect(Collectors.toList());
    }
}
