//! tests: J08001 inherited-abstract-methods-most-specific-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7a4fdd99d7060697
// The AWS SDK's `GetObjectResponse.Builder` inherits `S3Response build()`
// from `S3Response.Builder` and `GetObjectResponse build()` from
// `SdkBuilder<Builder, GetObjectResponse>`; of abstract methods with the same
// signature the call takes the one with the most specific return type (JLS
// 15.12.2.5), so `builder().build()` is a `GetObjectResponse`.
interface SdkBuilder<B extends SdkBuilder<B, T>, T> {
    T build();
}

interface CopyableBuilder<B extends CopyableBuilder<B, T>, T> extends SdkBuilder<B, T> {}

class SdkResponse {
    interface Builder {
        Builder sdkHttpResponse(String response);

        SdkResponse build();
    }
}

class S3Response extends SdkResponse {
    interface Builder extends SdkResponse.Builder {
        @Override
        S3Response build();
    }
}

class GetObjectResponse extends S3Response {
    interface Builder extends S3Response.Builder, CopyableBuilder<Builder, GetObjectResponse> {
        Builder contentRange(String range);
    }

    static Builder builder() {
        return null;
    }
}

class Use {
    GetObjectResponse m() {
        GetObjectResponse response = GetObjectResponse.builder().contentRange("bytes").build();
        S3Response base = GetObjectResponse.builder().build();
        return GetObjectResponse.builder().build();
    }
}
