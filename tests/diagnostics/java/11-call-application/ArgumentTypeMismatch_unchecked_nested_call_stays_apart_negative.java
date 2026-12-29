//! tests: J11003 unchecked-nested-call-stays-apart
//! expect: none
//! verdict: javac 27.0.1.1 accept h=68edaff8d7ffd4fe
// A class-file generic call applicable only by an unchecked conversion, here
// `sendAsync` given a raw `BodyHandler`, has an erased result and joins no
// enclosing call's inference (JLS 18.5.2.1), so `when(...)` stubs a raw
// `CompletableFuture` that takes any future (spring's
// `JdkClientHttpRequestTests`).
import java.io.InputStream;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.util.concurrent.CompletableFuture;

class UncheckedApart {
    interface OngoingStubbing<T> {
        OngoingStubbing<T> thenReturn(T value);
    }

    static <T> OngoingStubbing<T> when(T methodCall) {
        return null;
    }

    static <T> T any(Class<T> type) {
        return null;
    }

    @SuppressWarnings("unchecked")
    void run(HttpClient client) {
        CompletableFuture<HttpResponse<InputStream>> future = new CompletableFuture<>();
        when(client.sendAsync(any(HttpRequest.class), any(HttpResponse.BodyHandler.class))).thenReturn(future);
    }
}
