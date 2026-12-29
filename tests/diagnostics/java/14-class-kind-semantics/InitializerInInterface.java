//! verdict: javac 27.0.1.1 reject h=a67a8782228886ac compiler.err.initializer.not.allowed@5:5 compiler.err.initializer.not.allowed@9:12
interface Settings {
    int LIMIT = 3;

    {
//  ^ J14019 instance-initializer-in-an-interface
    }

    static {
//         ^ J14019 static-initializer-in-an-interface
    }
}
