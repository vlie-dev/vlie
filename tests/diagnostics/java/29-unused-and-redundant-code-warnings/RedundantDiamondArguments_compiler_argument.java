//! tests: J29003 compiler-argument
//! options: -XDfind=diamond
//! verdict: javac 25.0.5 accept h=ad63866798c14735 compiler.warn.diamond.redundant.args@5:38
class Lists<X> {
    Lists<String> strings = new Lists<String>();
//~^ J29003 compiler-argument
}
