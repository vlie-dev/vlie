//! xlint: -XDuseBeforeDeclarationWarning
//! tests: J24012 instance-field-read-through-this
//! varies: a parenthesized assignment target, a compound assignment, and qualified value and type receivers
//! verdict: javac 27.0.1.1 accept h=5205631cabad494e compiler.warn.forward.ref@9:25 compiler.warn.forward.ref@10:23 compiler.warn.forward.ref@12:36 compiler.warn.self.ref@14:21
package p;
class Settings {
    Settings other = null;
    int assigned = ((this.later) = 2);
    int compound = (this.later += 1); //~ J24012
    int copied = other.later; //~ J24012
    int later;
    static int qualified = Settings.next; //~ J24012
    static int next;
    int same = (this.same); //~ J24015
}
