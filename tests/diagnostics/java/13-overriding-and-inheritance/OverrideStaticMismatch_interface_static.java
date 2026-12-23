//! verdict: javac 25.0.5 reject h=bee1f40b37215210 compiler.err.override.static(compiler.misc.clashes.with,-)@6:17
interface Shape {
    void draw();
}
interface Square extends Shape {
    static void draw() {}
    //~^ J13029 interface-static-method-clashes
}
