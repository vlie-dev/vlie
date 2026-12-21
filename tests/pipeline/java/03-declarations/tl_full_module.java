// ===== file: com.example.app/com/example/api/Api.java =====
package com.example.api;

public class Api {}
// ===== file: com.example.app/com/example/internal/Internal.java =====
package com.example.internal;

public class Internal {}
// ===== file: com.example.app/com/example/Service.java =====
package com.example;

public interface Service {}
// ===== file: com.example.app/com/example/ServiceImpl.java =====
package com.example;

public class ServiceImpl implements Service {}
// ===== file: com.example.app/module-info.java =====
module com.example.app {
    requires java.base;
    requires transitive java.logging;
    exports com.example.api;
    opens com.example.internal to com.example.test;
    uses com.example.Service;
    provides com.example.Service with com.example.ServiceImpl;
}
