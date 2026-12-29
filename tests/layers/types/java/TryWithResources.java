import java.io.*;
class TryWithResources {
    int readFile(String path) throws Exception {
        try (BufferedReader r = new BufferedReader(new FileReader(path))) {
            return r.read();
        }
    }
}
