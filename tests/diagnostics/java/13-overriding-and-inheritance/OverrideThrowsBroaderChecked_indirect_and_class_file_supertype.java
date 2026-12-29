//! verdict: javac 27.0.1.1 reject h=5ad12da781bad817 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@12:10 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.implement,-)@18:17
import java.io.IOException;

class Base {
    void run() {}
}

class Middle extends Base {}

class Leaf extends Middle {
    @Override
    void run() throws IOException {}
//  ^ J13006 override-of-indirect-supertype-method
}

class Job implements Runnable {
    @Override
    public void run() throws Exception {}
//  ^ J13006 override-of-class-file-method
}
