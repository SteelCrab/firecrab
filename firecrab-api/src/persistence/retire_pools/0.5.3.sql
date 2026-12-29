-- Firecrab 0.5.3 service, two ready, one leased, one draining.
CREATE TABLE vms (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    state TEXT NOT NULL,
    template TEXT NOT NULL,
    template_version TEXT NOT NULL,
    template_kernel_sha256 TEXT NOT NULL,
    template_rootfs_sha256 TEXT NOT NULL,
    template_boot_args_sha256 TEXT NOT NULL,
    cpu INTEGER NOT NULL,
    ram INTEGER NOT NULL,
    disk_gb INTEGER NOT NULL DEFAULT 2,
    egress_policy TEXT NOT NULL DEFAULT 'internet',
    micro_network_id TEXT,
    storage_root TEXT NOT NULL DEFAULT 'default',
    disk_generation TEXT,
    last_runtime_id TEXT,
    purpose TEXT NOT NULL DEFAULT 'instance',
    env TEXT NOT NULL DEFAULT '{}',
    security_group_id TEXT
) STRICT;
INSERT INTO "vms" VALUES('6e535a8a-be4b-4a76-84f8-272b1d6b0977','pool-ci-7a04e88e','running','ubuntu-rootfs-26.04','v1','6923dd1bc0460082c5d55a831908c24a282860b7f1cd6c2b79cf1bc8857c639c','1a6ea39fb53f42c8516b528a87c91e7b3e51ba88d192c5ae6f802139492085df','2b98586d9905a605c295d77c61e8cfd2027ae5b8a04eefa9018436f6ad114297',1,128,1,'internet','d2d70635-5bac-4b15-b39c-67315ea1fc56','default','80f50aca-a236-4423-9140-0845dfce9cca','a123d9b9-78f7-4d38-8019-61f1f5150f6a','pool','{}',NULL);
INSERT INTO "vms" VALUES('e87e2803-a9c6-45d2-9bf4-476c9f9552ea','pool-ci-243f0989','running','ubuntu-rootfs-26.04','v1','6923dd1bc0460082c5d55a831908c24a282860b7f1cd6c2b79cf1bc8857c639c','1a6ea39fb53f42c8516b528a87c91e7b3e51ba88d192c5ae6f802139492085df','2b98586d9905a605c295d77c61e8cfd2027ae5b8a04eefa9018436f6ad114297',1,128,1,'internet','d2d70635-5bac-4b15-b39c-67315ea1fc56','default','7d876fa1-7b68-48e0-86ae-0168117afca9','caa651ef-b1d9-4926-8c8e-abfe94680a52','pool','{}',NULL);
INSERT INTO "vms" VALUES('076f1394-8667-4c3a-83c8-49c7d89d5b93','pool-ci-1698bee0','stopping','ubuntu-rootfs-26.04','v1','6923dd1bc0460082c5d55a831908c24a282860b7f1cd6c2b79cf1bc8857c639c','1a6ea39fb53f42c8516b528a87c91e7b3e51ba88d192c5ae6f802139492085df','2b98586d9905a605c295d77c61e8cfd2027ae5b8a04eefa9018436f6ad114297',1,128,1,'internet','d2d70635-5bac-4b15-b39c-67315ea1fc56','default','a39ed29c-930f-4d27-9f27-3cee486e6045','ce3c5bc9-1cb4-45a5-aab1-f83e53c6c8de','pool','{}',NULL);
INSERT INTO "vms" VALUES('67295aa6-1f59-46a9-9729-ec6f595273e5','pool-ci-99c52bae','running','ubuntu-rootfs-26.04','v1','6923dd1bc0460082c5d55a831908c24a282860b7f1cd6c2b79cf1bc8857c639c','1a6ea39fb53f42c8516b528a87c91e7b3e51ba88d192c5ae6f802139492085df','2b98586d9905a605c295d77c61e8cfd2027ae5b8a04eefa9018436f6ad114297',1,128,1,'internet','d2d70635-5bac-4b15-b39c-67315ea1fc56','default','5632d5b3-3288-4a62-8a5c-5543ccc06651','bb2d7fb4-56eb-48a0-86ab-139d4ed595bd','pool','{}',NULL);
CREATE INDEX vms_security_group ON vms(security_group_id);
CREATE TABLE micro_networks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    subnet_cidr TEXT NOT NULL,
    internet_enabled INTEGER NOT NULL DEFAULT 1,
    uplink TEXT,
    ipv6_cidr TEXT,
    ipv6_address_mode TEXT,
    dns_mode TEXT NOT NULL DEFAULT 'legacy_forward'
) STRICT;
INSERT INTO "micro_networks" VALUES('d2d70635-5bac-4b15-b39c-67315ea1fc56','test-net','172.31.0.0/24',1,NULL,NULL,NULL,'legacy_forward');
CREATE TABLE network_leases (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    vm_id TEXT NOT NULL,
    ipv4 TEXT NOT NULL,
    mac TEXT NOT NULL,
    allocated_at TEXT NOT NULL,
    released_at TEXT,
    micro_network_id TEXT,
    ipv6 TEXT
) STRICT;
INSERT INTO "network_leases" VALUES(1,'6e535a8a-be4b-4a76-84f8-272b1d6b0977','172.31.0.2','02:fc:41:c5:8c:aa','2026-12-29 04:14:38',NULL,'d2d70635-5bac-4b15-b39c-67315ea1fc56',NULL);
INSERT INTO "network_leases" VALUES(2,'e87e2803-a9c6-45d2-9bf4-476c9f9552ea','172.31.0.3','02:fc:05:bf:b0:0c','2026-12-29 04:14:38',NULL,'d2d70635-5bac-4b15-b39c-67315ea1fc56',NULL);
INSERT INTO "network_leases" VALUES(3,'076f1394-8667-4c3a-83c8-49c7d89d5b93','172.31.0.4','02:fc:ae:6d:21:4d','2026-12-29 04:14:39',NULL,'d2d70635-5bac-4b15-b39c-67315ea1fc56',NULL);
INSERT INTO "network_leases" VALUES(4,'67295aa6-1f59-46a9-9729-ec6f595273e5','172.31.0.5','02:fc:44:f3:3e:49','2026-12-29 04:14:39',NULL,'d2d70635-5bac-4b15-b39c-67315ea1fc56',NULL);
CREATE UNIQUE INDEX network_leases_active_vm ON network_leases(vm_id) WHERE released_at IS NULL;
CREATE UNIQUE INDEX network_leases_active_ipv4 ON network_leases(ipv4) WHERE released_at IS NULL;
CREATE UNIQUE INDEX network_leases_active_mac ON network_leases(mac) WHERE released_at IS NULL;
CREATE TABLE vm_pools (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    template TEXT NOT NULL,
    template_version TEXT NOT NULL,
    cpu INTEGER NOT NULL,
    ram INTEGER NOT NULL,
    disk_gb INTEGER NOT NULL,
    egress_policy TEXT NOT NULL,
    micro_network_id TEXT NOT NULL,
    storage_root TEXT NOT NULL,
    min_ready INTEGER NOT NULL,
    max_size INTEGER NOT NULL,
    lease_ttl_seconds INTEGER NOT NULL,
    deleting INTEGER NOT NULL DEFAULT 0,
    created_at_ms INTEGER NOT NULL
);
INSERT INTO "vm_pools" VALUES('59000808-9843-4d83-b381-7c70253dde24','ci','ubuntu-rootfs-26.04','v1',1,128,1,'internet','d2d70635-5bac-4b15-b39c-67315ea1fc56','default',4,4,600,0,1798517678697);
CREATE TABLE vm_pool_members (
    vm_id TEXT PRIMARY KEY,
    pool_id TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL
);
INSERT INTO "vm_pool_members" VALUES('6e535a8a-be4b-4a76-84f8-272b1d6b0977','59000808-9843-4d83-b381-7c70253dde24','ready',1798517678697);
INSERT INTO "vm_pool_members" VALUES('e87e2803-a9c6-45d2-9bf4-476c9f9552ea','59000808-9843-4d83-b381-7c70253dde24','ready',1798517678697);
INSERT INTO "vm_pool_members" VALUES('076f1394-8667-4c3a-83c8-49c7d89d5b93','59000808-9843-4d83-b381-7c70253dde24','draining',1798517678697);
INSERT INTO "vm_pool_members" VALUES('67295aa6-1f59-46a9-9729-ec6f595273e5','59000808-9843-4d83-b381-7c70253dde24','leased',1798517678697);
CREATE TABLE vm_pool_leases (
    id TEXT PRIMARY KEY,
    pool_id TEXT NOT NULL,
    vm_id TEXT NOT NULL,
    state TEXT NOT NULL,
    idempotency_key TEXT,
    acquired_at_ms INTEGER NOT NULL,
    expires_at_ms INTEGER NOT NULL,
    ended_at_ms INTEGER
);
INSERT INTO "vm_pool_leases" VALUES('87516736-70e8-4fcd-b312-2dbac440bb4f','59000808-9843-4d83-b381-7c70253dde24','076f1394-8667-4c3a-83c8-49c7d89d5b93','released',NULL,1798517684226,1798518284226,1798517684239);
INSERT INTO "vm_pool_leases" VALUES('417630cf-1e1b-4eae-94f9-e8f226d4ef22','59000808-9843-4d83-b381-7c70253dde24','67295aa6-1f59-46a9-9729-ec6f595273e5','active',NULL,1798517684232,1798518284232,NULL);
CREATE UNIQUE INDEX vm_pool_leases_idempotency ON vm_pool_leases(pool_id, idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE UNIQUE INDEX vm_pool_leases_active_vm ON vm_pool_leases(vm_id) WHERE state = 'active';
