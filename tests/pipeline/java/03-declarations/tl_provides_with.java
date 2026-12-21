// ===== file: m/com/example/Service.java =====
package com.example;

public interface Service {}
// ===== file: m/com/example/ServiceImpl.java =====
package com.example;

public class ServiceImpl implements Service {}
// ===== file: m/module-info.java =====
module m { provides com.example.Service with com.example.ServiceImpl; }
