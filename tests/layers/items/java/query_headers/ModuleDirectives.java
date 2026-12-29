// ===== file: module-info.java =====
open module com.example.app {
    requires java.sql;
    requires static transitive com.example.api;
    exports com.example.pub;
    exports com.example.internal to com.example.friend, com.example.test;
    opens com.example.model to com.example.orm;
    uses com.example.spi.Service;
    provides com.example.spi.Service with com.example.impl.DefaultService;
}
