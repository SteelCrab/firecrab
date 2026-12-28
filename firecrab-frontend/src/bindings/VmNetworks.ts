export type VmNetworkResponse = {
  networkId: string;
  ipv4: string;
  ipv6: string | null;
  mac: string;
  internet: boolean;
  securityGroupId: string | null;
};

export type VmNetworkLock = {
  kind: "firecrab" | "stack" | "setup" | (string & {});
  name?: string;
};

export type UpdateVmNetworksRequest = {
  networks: Array<{
    networkId: string;
    ipv4?: string;
    internet: boolean;
    securityGroupId?: string | null;
  }>;
};
