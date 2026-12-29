//! tests: J11003 raw-type-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6c33561053fa4a0e
interface Reference {}

interface ClassReference extends Reference {}

class Node {}

class Parameter extends Node {}

class Declaration<N extends Reference> {
    Declaration(N declaringType, String name) {}
}

class NodeList<N extends Node> {
    @SafeVarargs
    NodeList(N... nodes) {}
}

class Factory {
    @SuppressWarnings({"rawtypes", "unchecked"})
    void run(ClassReference type, Parameter first, Parameter second) {
        Object declaration = new Declaration(type, "name");
        Object nodes = new NodeList(first, second);
    }
}
