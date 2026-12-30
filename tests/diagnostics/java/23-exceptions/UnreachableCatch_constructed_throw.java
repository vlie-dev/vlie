//! verdict: javac 27.0.1.1 accept h=3001ffdb607f9c29 compiler.warn.unreachable.catch@9:9 compiler.warn.unreachable.catch.1@22:9
import java.io.*;
class T {
    void a() {
        try {
            throw new FileNotFoundException();
        }
        catch (FileNotFoundException exc) { }
        catch (IOException exc) { }
//      ^^^^^ J23006 catch-after-subclass-catch
    }
    void b() {
        try {
            if (true) {
                throw new FileNotFoundException();
            } else {
                throw new EOFException();
            }
        }
        catch (FileNotFoundException fnf) { }
        catch (EOFException eof) { }
        catch (IOException ex) { }
//      ^^^^^ J23006 catch-after-subclass-catch
    }
}
