//! tests: J13006 overload-in-supertype
//! expect: none
//! from: spring-framework AbstractJsonHttpMessageConverter, checkstyle InputUnusedImportsShadowed
//! verdict: javac 27.0.1.1 accept h=dc65582d3f856288
import java.io.IOException;
import java.io.OutputStream;
import java.io.Writer;
import java.lang.reflect.Type;
import java.util.concurrent.Callable;

abstract class GenericConverter<T> {
    protected abstract void writeInternal(T t, Type type, OutputStream out) throws IOException;
}

abstract class JsonConverter extends GenericConverter<Object> {
    @Override
    protected final void writeInternal(Object o, Type type, OutputStream out) throws IOException {}

    protected abstract void writeInternal(Object object, Type type, Writer writer) throws Exception;
}

class Task implements Callable<String> {
    @Override
    public String call() throws Exception {
        return "";
    }
}
