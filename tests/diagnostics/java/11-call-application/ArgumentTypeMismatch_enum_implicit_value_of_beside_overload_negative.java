//! tests: J11003 enum-implicit-value-of-beside-overload
//! expect: none
//! from: micronaut-core SharedHttpConvertersRegistrar
//! verdict: javac 27.0.1.1 accept h=c037636d4506fd5b
import java.util.function.Function;

enum HttpVersion {
    HTTP_1_0, HTTP_1_1;

    public static HttpVersion valueOf(double v) {
        return v < 1.1 ? HTTP_1_0 : HTTP_1_1;
    }
}

class Registrar {
    Function<String, HttpVersion> converter() {
        return s -> {
            try {
                return HttpVersion.valueOf(Double.parseDouble(s));
            } catch (NumberFormatException e) {
                return HttpVersion.valueOf(s);
            }
        };
    }

    HttpVersion direct(String s) {
        return HttpVersion.valueOf(s);
    }
}
