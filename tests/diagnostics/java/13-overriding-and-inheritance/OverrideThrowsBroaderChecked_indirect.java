//! verdict: javac 27.0.1.1 reject h=7b5a992d84fbd854 compiler.err.override.meth.doesnt.throw(compiler.misc.clashes.with,-)@5:10
interface Task<E extends Exception> { void run() throws E; }
interface Bridge<F extends Exception> extends Task<F> {}
interface Narrow extends Bridge<java.io.IOException> {
    void run() throws Exception; //~ J13006 indirect-class-variable
}
class Worker implements Bridge<java.io.IOException> {
    public void run() throws java.io.FileNotFoundException {}
}
