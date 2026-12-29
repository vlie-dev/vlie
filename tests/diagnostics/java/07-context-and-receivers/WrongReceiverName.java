//! verdict: javac 27.0.1.1 reject h=0b2e4a0c4e865f8d compiler.err.wrong.receiver@4:29
class Node {
    Node next;
    void link(Node next.next) { }
//~^ J07013 qualified-name-without-this
}
