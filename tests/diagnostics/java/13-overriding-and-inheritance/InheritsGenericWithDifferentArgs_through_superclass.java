//! tests: J13002 through-superclass
//! verdict: javac 27.0.1.1 reject h=7c66d50fdbe757e1 compiler.err.cant.inherit.diff.arg@9:1
class Base implements Comparable<String> {
    public int compareTo(String other) {
        return 0;
    }
}

class Sub extends Base implements Comparable<Integer> {}
//~^ J13002 through-superclass
