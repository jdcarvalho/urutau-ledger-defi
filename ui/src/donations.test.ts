import { describe, expect, it } from "vitest";
import { donationAddresses, donationUri, type DonationAddress } from "./donations";

const list: DonationAddress[] = [
  { id: "btc", scheme: "bitcoin", address: " bc1qexampleexampleexampleexample0000 " },
  { id: "evm", scheme: null, address: "" },
];

describe("donations", () => {
  it("hides entries without an address", () => {
    expect(donationAddresses(list).map((d) => d.id)).toEqual(["btc"]);
    expect(donationAddresses([])).toEqual([]);
  });

  it("encodes Bitcoin as a BIP-21 URI and EVM as the plain address", () => {
    expect(donationUri(list[0])).toBe("bitcoin:bc1qexampleexampleexampleexample0000");
    expect(
      donationUri({ id: "evm", scheme: null, address: "0xAbC0000000000000000000000000000000000001" }),
    ).toBe("0xAbC0000000000000000000000000000000000001");
  });
});
