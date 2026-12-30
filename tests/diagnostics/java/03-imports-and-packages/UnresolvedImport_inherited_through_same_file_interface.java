//! verdict: javac 27.0.1.1 reject h=11092af8270a6fbb compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:14
package p;
import p.Impl.Token;
//~^ J03001 member-type-inherited-through-a-class-of-the-same-file
interface Holder { class Token {} }
class Impl implements Holder {}
