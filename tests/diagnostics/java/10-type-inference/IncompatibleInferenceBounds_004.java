//! verdict: javac 27.0.1.1 reject h=71f2aa4abc7826d8 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@3:75
import java.util.List;
class T { <X> void up(List<? super X> a, X b) {} void f(List<String> s) { up(s, 1); } }
                                                                       // ^^^^^^^^ J10002 conflicting-upper-and-lower-bounds
