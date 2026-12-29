//! tests: J32003 shadowed-or-aliased-name
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=9c6f381d826c560c
import java.io.Closeable;
import java.io.IOException;
import java.io.Reader;
import java.io.StringReader;

class Shadowed {
    Reader reader;

    static class Custom implements AutoCloseable {
        public void close() {}
        public void close(int x) {}
    }

    void run(Reader outer) throws IOException {
        try (Reader reader = new StringReader("")) {
            this.reader.close();
            Reader alias = reader;
            alias.close();
            Closeable mr = reader::close;
            mr.toString();
        }
        try (Reader r = new StringReader("")) {
            r.read();
            class ParamShadow {
                void k(Reader r) throws IOException {
                    r.close();
                }
            }
            class FieldShadow {
                Reader r;
                void k() throws IOException {
                    r.close();
                }
            }
        }
        try (outer) {
            outer.close();
        }
        try (Custom c = new Custom()) {
            c.close(1);
        }
    }
}
