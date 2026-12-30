//! verdict: javac 27.0.1.1 reject h=b615b5493df25709 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:20
package p;
import p.Grandchild.Inner;
//~^ J03001 member-type-inherited-through-a-class-of-the-same-file
import p.Grandchild.Inner.*;
//~^ J03001 on-demand-import-through-a-class-of-the-same-file
class Root { static class Inner {} }
class Middle extends Root {}
class Grandchild extends Middle {}
