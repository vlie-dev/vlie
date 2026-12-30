//! verdict: javac 27.0.1.1 reject h=a84eb9136f2aa653 compiler.err.already.defined(-,kindname.type.variable)@2:15 compiler.err.already.defined(-,kindname.type.variable)@4:9
class Pair<T, T> {
//            ^ J05008 class-type-parameter-listed-twice
    <U, U> void swap() {}
//      ^ J05008 method-type-parameter-listed-twice
}
