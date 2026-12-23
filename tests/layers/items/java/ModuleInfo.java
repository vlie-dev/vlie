// ===== file: m/module-info.java =====
@Deprecated(forRemoval = true)
open module com.example.app {
    requires static transitive java.base;
    exports com.example.api to com.example.client, com.example.test;
    opens com.example.internal;
    uses com.example.api.Service;
    provides com.example.api.Service with com.example.internal.Impl;
}
