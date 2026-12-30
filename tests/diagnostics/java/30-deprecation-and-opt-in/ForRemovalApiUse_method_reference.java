//! tests: J30001 method-reference-to-member-for-removal
//! verdict: javac 27.0.1.1 accept h=7b9454a72ceafcc1 compiler.warn.has.been.deprecated.for.removal@46:52 compiler.warn.has.been.deprecated.for.removal@48:29 compiler.warn.has.been.deprecated.for.removal@50:38
import java.io.IOException;
import java.util.function.Supplier;

class Resource {
    @Deprecated(since = "12", forRemoval = true)
    public Object newChannel() throws IOException {
        return null;
    }

    public Object newStream() throws IOException {
        return null;
    }

    @Deprecated(forRemoval = true)
    public Resource() {
    }

    Supplier<Resource> own() {
        return Resource::new;
    }
}

interface Executable {
    void execute() throws Throwable;
}

class Assertions {
    static <T extends Throwable> T assertThrows(Class<T> type, Executable executable) {
        return null;
    }

    static <T extends Throwable> T assertThrows(Class<T> type, Executable executable, String message) {
        return null;
    }

    static <T extends Throwable> T assertThrows(Class<T> type, Executable executable, Supplier<String> message) {
        return null;
    }
}

class ResourceTest {
    void nonExistent(Resource resource) {
        Assertions.assertThrows(IOException.class, resource::newStream);
        Assertions.assertThrows(IOException.class, resource::newChannel);
        //~^ J30001 method-reference-to-member-for-removal
        Executable direct = resource::newChannel;
        //~^ J30001 method-reference-to-member-for-removal
        Supplier<Resource> created = Resource::new;
        //~^ J30001 method-reference-to-member-for-removal
    }
}
