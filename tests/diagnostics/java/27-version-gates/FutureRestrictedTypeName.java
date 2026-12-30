//! tests: J27016 type-named-by-a-future-restricted-identifier
//! release: 15
//! verdict: javac 27.0.1.1 accept h=0fcda59475366f35 compiler.warn.restricted.type.not.allowed.preview@5:11 compiler.warn.restricted.type.not.allowed.preview@7:11 compiler.warn.restricted.type.not.allowed.preview@9:11 compiler.warn.restricted.type.not.allowed.preview@11:5
class Names {
    class record {}
    //~^ J27016 type-named-by-a-future-restricted-identifier
    class sealed {}
    //~^ J27016 type-named-by-a-future-restricted-identifier
    class permits {}
    //~^ J27016 type-named-by-a-future-restricted-identifier
    permits field;
    //~^ J27016 type-named-by-a-future-restricted-identifier
}
