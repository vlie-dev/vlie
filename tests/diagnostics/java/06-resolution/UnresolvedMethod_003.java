//! verdict: javac 25.0.5 reject h=1b1c395391648027 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@10:10 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@12:10
class Node {
    int value;
    Node next;
}

class UnresolvedMethod_003 {
    void test() {
        Node n = new Node();
        n.getValue();
     // ^^^^^^^^^^^^ J06005 method-missing-on-source-type
        n.setNext(null);
     // ^^^^^^^^^^^^^^^ J06005
    }
}
