//! The layer pinned by published vectors: BIP-39, BIP-32, BIP-44/49/84/86,
//! Bitcoin Core's signed-message vector. (Transaction vectors, BIP-143 and
//! BIP-341, are in `tx.rs`.)

use super::*;
use alloc::string::ToString;
use outscript::bip32::{UPUB, XPRV, XPUB, ZPRV, ZPUB};

const ABANDON: &str =
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

// -- BIP-39 ------------------------------------------------------------------------

#[test]
fn wordlist_is_the_published_one() {
    let words: Vec<&str> = Language::English.words().collect();
    assert_eq!(words.len(), 2048);
    // SHA-256 of BIP-39's english.txt, one word per line.
    let file = words.join("\n") + "\n";
    assert_eq!(
        hex(&outscript::hash::sha256_once(file.as_bytes())),
        "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda"
    );
}

/// From the BIP-39 test vectors (`vectors.json`, which BIP-39 links):
/// entropy, mnemonic, seed, all with the passphrase "TREZOR".
const VECTORS: &[(&str, &str, &str)] = &[
    (
        "00000000000000000000000000000000",
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04",
    ),
    (
        "ffffffffffffffffffffffffffffffff",
        "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
        "ac27495480225222079d7be181583751e86f571027b0497b5b5d11218e0a8a13332572917f0f8e5a589620c6f15b11c61dee327651a14c34e18231052e48c069",
    ),
    (
        "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo vote",
        "dd48c104698c30cfe2b6142103248622fb7bb0ff692eebb00089b32d22484e1613912f0a5b694407be899ffd31ed3992c456cdf60f5d4564b8ba3f05a69890ad",
    ),
    (
        "9f6a2878b2520799a44ef18bc7df394e7061a224d2c33cd015b157d746869863",
        "panda eyebrow bullet gorilla call smoke muffin taste mesh discover soft ostrich alcohol speed nation flash devote level hobby quick inner drive ghost inside",
        "72be8e052fc4919d2adf28d5306b5474b0069df35b02303de8c1729c9538dbb6fc2d731d5f832193cd9fb6aeecbc469594a70e3dd50811b5067f3b88b28c3e8d",
    ),
    (
        "f585c11aec520db57dd353c69554b21a89b20fb0650966fa0a9d6f74fd989d8f",
        "void come effort suffer camp survey warrior heavy shoot primary clutch crush open amazing screen patrol group space point ten exist slush involve unfold",
        "01f5bced59dec48e362f2c45b5de68b9fd6c92c6634f44d6d40aab69056506f0e35524a518034ddc1192e1dacd32c1ed3eaa3c3b131c88ed8e7e54c49a5d0998",
    ),
];

#[test]
fn bip39_published_vectors() {
    for (ent, words, s) in VECTORS {
        let e = bip39::mnemonic_to_entropy(Language::English, words).unwrap();
        assert_eq!(hex(e.as_bytes()), *ent);
        assert_eq!(
            bip39::entropy_to_mnemonic(Language::English, &unhex(ent).unwrap())
                .unwrap()
                .as_str(),
            *words
        );
        assert_eq!(hex(&seed(words, "TREZOR").unwrap()), *s);
        assert_eq!(check_mnemonic(words).unwrap(), words.split(' ').count());
    }
}

#[test]
fn mnemonic_as_read_off_a_screen() {
    let abandon11 = "abandon ".repeat(11);
    assert_eq!(check_mnemonic(&(abandon11.clone() + "about")).unwrap(), 12);
    // Any case, any whitespace: the seed is the canonical spelling's.
    let shouted = "  ABANDON  ".repeat(11) + "\tabout\n";
    assert_eq!(check_mnemonic(&shouted).unwrap(), 12);
    assert_eq!(seed(&shouted, "").unwrap(), seed(ABANDON, "").unwrap());
    assert!(check_mnemonic(&(abandon11.clone() + "abandon")).is_err());
    assert!(check_mnemonic(&(abandon11.clone() + "bitcoin")).is_err());
    assert!(check_mnemonic(&abandon11).is_err());
    assert!(seed(&(abandon11.clone() + "abandon"), "").is_err());
    assert!(matches!(
        seed(&(abandon11 + "about"), "é"),
        Err(Error::Unsupported(_))
    ));
}

// -- BIP-32 ------------------------------------------------------------------------

/// BIP-32 test vectors 1 to 4: seed, then (path, xpub, xprv).
fn bip32_chain(seed_hex: &str, chain: &[(&str, &str, &str)]) {
    let m = ExtendedPrivKey::from_seed(&unhex(seed_hex).unwrap()).unwrap();
    for (path, xpub, xprv) in chain {
        let p = DerivationPath::parse(path).unwrap();
        let k = m.derive_path(p).unwrap();
        assert_eq!(k.neuter().encode(XPUB), *xpub, "{path}");
        assert_eq!(k.encode(XPRV).as_str(), *xprv, "{path}");
        let (v, back) = ExtendedKey::decode(xpub).unwrap();
        assert_eq!((v, back.to_public()), (XPUB, k.neuter()));
        let (v, back) = ExtendedKey::decode(xprv).unwrap();
        assert_eq!((v, back.to_public()), (XPRV, k.neuter()));
        // Public derivation of the last step agrees, when it is not hardened.
        let idx: Vec<u32> = p.iter().collect();
        if let Some((&last, head)) = idx.split_last()
            && last & HARDENED == 0
        {
            let parent = m.derive_path(head.iter().copied()).unwrap();
            assert_eq!(parent.neuter().derive_child(last).unwrap(), k.neuter());
        }
    }
}

#[test]
fn bip32_vector_1() {
    bip32_chain(
        "000102030405060708090a0b0c0d0e0f",
        &[
            (
                "m",
                "xpub661MyMwAqRbcFtXgS5sYJABqqG9YLmC4Q1Rdap9gSE8NqtwybGhePY2gZ29ESFjqJoCu1Rupje8YtGqsefD265TMg7usUDFdp6W1EGMcet8",
                "xprv9s21ZrQH143K3QTDL4LXw2F7HEK3wJUD2nW2nRk4stbPy6cq3jPPqjiChkVvvNKmPGJxWUtg6LnF5kejMRNNU3TGtRBeJgk33yuGBxrMPHi",
            ),
            (
                "m/0h",
                "xpub68Gmy5EdvgibQVfPdqkBBCHxA5htiqg55crXYuXoQRKfDBFA1WEjWgP6LHhwBZeNK1VTsfTFUHCdrfp1bgwQ9xv5ski8PX9rL2dZXvgGDnw",
                "xprv9uHRZZhk6KAJC1avXpDAp4MDc3sQKNxDiPvvkX8Br5ngLNv1TxvUxt4cV1rGL5hj6KCesnDYUhd7oWgT11eZG7XnxHrnYeSvkzY7d2bhkJ7",
            ),
            (
                "m/0h/1",
                "xpub6ASuArnXKPbfEwhqN6e3mwBcDTgzisQN1wXN9BJcM47sSikHjJf3UFHKkNAWbWMiGj7Wf5uMash7SyYq527Hqck2AxYysAA7xmALppuCkwQ",
                "xprv9wTYmMFdV23N2TdNG573QoEsfRrWKQgWeibmLntzniatZvR9BmLnvSxqu53Kw1UmYPxLgboyZQaXwTCg8MSY3H2EU4pWcQDnRnrVA1xe8fs",
            ),
            (
                "m/0h/1/2h",
                "xpub6D4BDPcP2GT577Vvch3R8wDkScZWzQzMMUm3PWbmWvVJrZwQY4VUNgqFJPMM3No2dFDFGTsxxpG5uJh7n7epu4trkrX7x7DogT5Uv6fcLW5",
                "xprv9z4pot5VBttmtdRTWfWQmoH1taj2axGVzFqSb8C9xaxKymcFzXBDptWmT7FwuEzG3ryjH4ktypQSAewRiNMjANTtpgP4mLTj34bhnZX7UiM",
            ),
            (
                "m/0h/1/2h/2",
                "xpub6FHa3pjLCk84BayeJxFW2SP4XRrFd1JYnxeLeU8EqN3vDfZmbqBqaGJAyiLjTAwm6ZLRQUMv1ZACTj37sR62cfN7fe5JnJ7dh8zL4fiyLHV",
                "xprvA2JDeKCSNNZky6uBCviVfJSKyQ1mDYahRjijr5idH2WwLsEd4Hsb2Tyh8RfQMuPh7f7RtyzTtdrbdqqsunu5Mm3wDvUAKRHSC34sJ7in334",
            ),
            (
                "m/0h/1/2h/2/1000000000",
                "xpub6H1LXWLaKsWFhvm6RVpEL9P4KfRZSW7abD2ttkWP3SSQvnyA8FSVqNTEcYFgJS2UaFcxupHiYkro49S8yGasTvXEYBVPamhGW6cFJodrTHy",
                "xprvA41z7zogVVwxVSgdKUHDy1SKmdb533PjDz7J6N6mV6uS3ze1ai8FHa8kmHScGpWmj4WggLyQjgPie1rFSruoUihUZREPSL39UNdE3BBDu76",
            ),
        ],
    );
}

#[test]
fn bip32_vector_2() {
    bip32_chain(
        "fffcf9f6f3f0edeae7e4e1dedbd8d5d2cfccc9c6c3c0bdbab7b4b1aeaba8a5a29f9c999693908d8a8784817e7b7875726f6c696663605d5a5754514e4b484542",
        &[
            (
                "m",
                "xpub661MyMwAqRbcFW31YEwpkMuc5THy2PSt5bDMsktWQcFF8syAmRUapSCGu8ED9W6oDMSgv6Zz8idoc4a6mr8BDzTJY47LJhkJ8UB7WEGuduB",
                "xprv9s21ZrQH143K31xYSDQpPDxsXRTUcvj2iNHm5NUtrGiGG5e2DtALGdso3pGz6ssrdK4PFmM8NSpSBHNqPqm55Qn3LqFtT2emdEXVYsCzC2U",
            ),
            (
                "m/0",
                "xpub69H7F5d8KSRgmmdJg2KhpAK8SR3DjMwAdkxj3ZuxV27CprR9LgpeyGmXUbC6wb7ERfvrnKZjXoUmmDznezpbZb7ap6r1D3tgFxHmwMkQTPH",
                "xprv9vHkqa6EV4sPZHYqZznhT2NPtPCjKuDKGY38FBWLvgaDx45zo9WQRUT3dKYnjwih2yJD9mkrocEZXo1ex8G81dwSM1fwqWpWkeS3v86pgKt",
            ),
            (
                "m/0/2147483647h",
                "xpub6ASAVgeehLbnwdqV6UKMHVzgqAG8Gr6riv3Fxxpj8ksbH9ebxaEyBLZ85ySDhKiLDBrQSARLq1uNRts8RuJiHjaDMBU4Zn9h8LZNnBC5y4a",
                "xprv9wSp6B7kry3Vj9m1zSnLvN3xH8RdsPP1Mh7fAaR7aRLcQMKTR2vidYEeEg2mUCTAwCd6vnxVrcjfy2kRgVsFawNzmjuHc2YmYRmagcEPdU9",
            ),
            (
                "m/0/2147483647h/1",
                "xpub6DF8uhdarytz3FWdA8TvFSvvAh8dP3283MY7p2V4SeE2wyWmG5mg5EwVvmdMVCQcoNJxGoWaU9DCWh89LojfZ537wTfunKau47EL2dhHKon",
                "xprv9zFnWC6h2cLgpmSA46vutJzBcfJ8yaJGg8cX1e5StJh45BBciYTRXSd25UEPVuesF9yog62tGAQtHjXajPPdbRCHuWS6T8XA2ECKADdw4Ef",
            ),
            (
                "m/0/2147483647h/1/2147483646h",
                "xpub6ERApfZwUNrhLCkDtcHTcxd75RbzS1ed54G1LkBUHQVHQKqhMkhgbmJbZRkrgZw4koxb5JaHWkY4ALHY2grBGRjaDMzQLcgJvLJuZZvRcEL",
                "xprvA1RpRA33e1JQ7ifknakTFpgNXPmW2YvmhqLQYMmrj4xJXXWYpDPS3xz7iAxn8L39njGVyuoseXzU6rcxFLJ8HFsTjSyQbLYnMpCqE2VbFWc",
            ),
            (
                "m/0/2147483647h/1/2147483646h/2",
                "xpub6FnCn6nSzZAw5Tw7cgR9bi15UV96gLZhjDstkXXxvCLsUXBGXPdSnLFbdpq8p9HmGsApME5hQTZ3emM2rnY5agb9rXpVGyy3bdW6EEgAtqt",
                "xprvA2nrNbFZABcdryreWet9Ea4LvTJcGsqrMzxHx98MMrotbir7yrKCEXw7nadnHM8Dq38EGfSh6dqA9QWTyefMLEcBYJUuekgW4BYPJcr9E7j",
            ),
        ],
    );
}

#[test]
fn bip32_vectors_3_and_4_keep_leading_zeros() {
    bip32_chain(
        "4b381541583be4423346c643850da4b320e46a87ae3d2a4e6da11eba819cd4acba45d239319ac14f863b8d5ab5a0d0c64d2e8a1e7d1457df2e5a3c51c73235be",
        &[
            (
                "m",
                "xpub661MyMwAqRbcEZVB4dScxMAdx6d4nFc9nvyvH3v4gJL378CSRZiYmhRoP7mBy6gSPSCYk6SzXPTf3ND1cZAceL7SfJ1Z3GC8vBgp2epUt13",
                "xprv9s21ZrQH143K25QhxbucbDDuQ4naNntJRi4KUfWT7xo4EKsHt2QJDu7KXp1A3u7Bi1j8ph3EGsZ9Xvz9dGuVrtHHs7pXeTzjuxBrCmmhgC6",
            ),
            (
                "m/0h",
                "xpub68NZiKmJWnxxS6aaHmn81bvJeTESw724CRDs6HbuccFQN9Ku14VQrADWgqbhhTHBaohPX4CjNLf9fq9MYo6oDaPPLPxSb7gwQN3ih19Zm4Y",
                "xprv9uPDJpEQgRQfDcW7BkF7eTya6RPxXeJCqCJGHuCJ4GiRVLzkTXBAJMu2qaMWPrS7AANYqdq6vcBcBUdJCVVFceUvJFjaPdGZ2y9WACViL4L",
            ),
        ],
    );
    bip32_chain(
        "3ddd5602285899a946114506157c7997e5444528f3003f6134712147db19b678",
        &[
            (
                "m",
                "xpub661MyMwAqRbcGczjuMoRm6dXaLDEhW1u34gKenbeYqAix21mdUKJyuyu5F1rzYGVxyL6tmgBUAEPrEz92mBXjByMRiJdba9wpnN37RLLAXa",
                "xprv9s21ZrQH143K48vGoLGRPxgo2JNkJ3J3fqkirQC2zVdk5Dgd5w14S7fRDyHH4dWNHUgkvsvNDCkvAwcSHNAQwhwgNMgZhLtQC63zxwhQmRv",
            ),
            (
                "m/0h",
                "xpub69AUMk3qDBi3uW1sXgjCmVjJ2G6WQoYSnNHyzkmdCHEhSZ4tBok37xfFEqHd2AddP56Tqp4o56AePAgCjYdvpW2PU2jbUPFKsav5ut6Ch1m",
                "xprv9vB7xEWwNp9kh1wQRfCCQMnZUEG21LpbR9NPCNN1dwhiZkjjeGRnaALmPXCX7SgjFTiCTT6bXes17boXtjq3xLpcDjzEuGLQBM5ohqkao9G",
            ),
            (
                "m/0h/1h",
                "xpub6BJA1jSqiukeaesWfxe6sNK9CCGaujFFSJLomWHprUL9DePQ4JDkM5d88n49sMGJxrhpjazuXYWdMf17C9T5XnxkopaeS7jGk1GyyVziaMt",
                "xprv9xJocDuwtYCMNAo3Zw76WENQeAS6WGXQ55RCy7tDJ8oALr4FWkuVoHJeHVAcAqiZLE7Je3vZJHxspZdFHfnBEjHqU5hG1Jaj32dVoS6XLT1",
            ),
        ],
    );
}

#[test]
fn bip32_vector_5_is_refused() {
    for s in [
        "xpub661MyMwAqRbcEYS8w7XLSVeEsBXy79zSzH1J8vCdxAZningWLdN3zgtU6LBpB85b3D2yc8sfvZU521AAwdZafEz7mnzBBsz4wKY5fTtTQBm",
        "xprv9s21ZrQH143K24Mfq5zL5MhWK9hUhhGbd45hLXo2Pq2oqzMMo63oStZzFGTQQD3dC4H2D5GBj7vWvSQaaBv5cxi9gafk7NF3pnBju6dwKvH",
        "xpub661MyMwAqRbcEYS8w7XLSVeEsBXy79zSzH1J8vCdxAZningWLdN3zgtU6Txnt3siSujt9RCVYsx4qHZGc62TG4McvMGcAUjeuwZdduYEvFn",
    ] {
        assert!(ExtendedKey::decode(s).is_err(), "{s}");
    }
}

#[test]
fn bip39_master_and_bip49_84_86_accounts() {
    // BIP-39 vectors.json: the master xprv with passphrase "TREZOR".
    let m = ExtendedPrivKey::from_seed(&seed(ABANDON, "TREZOR").unwrap()).unwrap();
    assert_eq!(
        m.encode(XPRV).as_str(),
        "xprv9s21ZrQH143K3h3fDYiay8mocZ3afhfULfb5GX8kCBdno77K4HiA15Tg23wpbeF1pLfs1c5SPmYHrEpTuuRhxMwvKDwqdKiGJS9XFKzUsAF"
    );
    // BIP-84 test vectors (no passphrase).
    let m = ExtendedPrivKey::from_seed(&seed(ABANDON, "").unwrap()).unwrap();
    assert_eq!(
        m.encode(ZPRV).as_str(),
        "zprvAWgYBBk7JR8Gjrh4UJQ2uJdG1r3WNRRfURiABBE3RvMXYSrRJL62XuezvGdPvG6GFBZduosCc1YP5wixPox7zhZLfiUm8aunE96BBa4Kei5"
    );
    assert_eq!(
        derive_key(ABANDON, "", "m/84'/0'/0'")
            .unwrap()
            .neuter()
            .encode(ZPUB),
        "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs"
    );
    // BIP-49 test vectors: testnet account.
    assert_eq!(
        derive_key(ABANDON, "", "m/49h/1h/0h")
            .unwrap()
            .neuter()
            .encode(UPUB),
        "upub5EFU65HtV5TeiSHmZZm7FUffBGy8UKeqp7vw43jYbvZPpoVsgU93oac7Wk3u6moKegAEWtGNF8DehrnHtv21XXEMYRUocHqguyjknFHYfgY"
    );
    // BIP-86 test vectors.
    assert_eq!(
        derive_key(ABANDON, "", "m/86h/0h/0h")
            .unwrap()
            .neuter()
            .encode(XPUB),
        "xpub6BgBgsespWvERF3LHQu6CnqdvfEvtMcQjYrcRzx53QJjSxarj2afYWcLteoGVky7D3UKDP9QyrLprQ3VCECoY49yfdDEHGCtMMj92pReUsQ"
    );
}

#[test]
fn paths() {
    let p = DerivationPath::parse("m/84h/0'/0H/0/1").unwrap();
    let idx: Vec<u32> = p.iter().collect();
    assert_eq!(idx, [84 | HARDENED, HARDENED, HARDENED, 0, 1]);
    assert_eq!(ScriptType::for_path(&p), ScriptType::P2wpkh);
    assert_eq!(
        ScriptType::for_path(&DerivationPath::parse("m/0/1").unwrap()),
        ScriptType::P2pkh
    );
    assert_eq!(DerivationPath::parse("m").unwrap().len(), 0);
    assert!(DerivationPath::parse("m/x").is_err());
    assert!(DerivationPath::parse("m/2147483648").is_err());
    assert!(derive_key(ABANDON, "", "m/x").is_err());
}

// -- addresses ---------------------------------------------------------------------

#[test]
fn bip84_vectors() {
    for (path, pubkey, addr) in [
        (
            "m/84'/0'/0'/0/0",
            "0330d54fd0dd420a6e5f8d3624f5f3482cae350f79d5f0753bf5beef9c2d91af3c",
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
        ),
        (
            "m/84'/0'/0'/0/1",
            "03e775fd51f0dfb8cd865d9ff1cca2a158cf651fe997fdc9fee9c1d3b5e995ea77",
            "bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g",
        ),
        (
            "m/84'/0'/0'/1/0",
            "03025324888e429ab8e3dbaf1f7802648b9cd01e9b418485c5fa4c1b9b5700e1a6",
            "bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el",
        ),
    ] {
        let k = derive_key(ABANDON, "", path).unwrap();
        let pk = k.public_key().serialize_compressed();
        assert_eq!(hex(&pk), pubkey, "{path}");
        assert_eq!(
            derive_address(ABANDON, "", path, None, Network::Main).unwrap(),
            addr
        );
        assert_eq!(
            address_to_script(addr, Network::Main).unwrap(),
            script_pubkey(&pk, ScriptType::P2wpkh).unwrap()
        );
    }
}

#[test]
fn bip49_vector() {
    assert_eq!(
        derive_address(ABANDON, "", "m/49h/1h/0h/0/0", None, Network::Test).unwrap(),
        "2Mww8dCYPUpKHofjgcXcBCEGmniw9CoaiD2"
    );
}

#[test]
fn bip86_vectors() {
    for (path, internal, output, addr) in [
        (
            "m/86'/0'/0'/0/0",
            "cc8a4bc64d897bddc5fbc2f670f7a8ba0b386779106cf1223c6fc5d7cd6fc115",
            "a60869f0dbcf1dc659c9cecbaf8050135ea9e8cdc487053f1dc6880949dc684c",
            "bc1p5cyxnuxmeuwuvkwfem96lqzszd02n6xdcjrs20cac6yqjjwudpxqkedrcr",
        ),
        (
            "m/86'/0'/0'/0/1",
            "83dfe85a3151d2517290da461fe2815591ef69f2b18a2ce63f01697a8b313145",
            "a82f29944d65b86ae6b5e5cc75e294ead6c59391a1edc5e016e3498c67fc7bbb",
            "bc1p4qhjn9zdvkux4e44uhx8tc55attvtyu358kutcqkudyccelu0was9fqzwh",
        ),
        (
            "m/86'/0'/0'/1/0",
            "399f1b2f4393f29a18c937859c5dd8a77350103157eb880f02e8c08214277cef",
            "882d74e5d0572d5a816cef0041a96b6c1de832f6f9676d9605c44d5e9a97d3dc",
            "bc1p3qkhfews2uk44qtvauqyr2ttdsw7svhkl9nkm9s9c3x4ax5h60wqwruhk7",
        ),
    ] {
        let k = derive_key(ABANDON, "", path).unwrap();
        assert_eq!(hex(&k.public_key().x_only()), internal, "{path}");
        assert_eq!(
            derive_address(ABANDON, "", path, None, Network::Main).unwrap(),
            addr
        );
        assert_eq!(
            hex(&address_to_script(addr, Network::Main).unwrap()),
            alloc::format!("5120{output}")
        );
    }
}

#[test]
fn bip44_and_networks() {
    // The widely published first BIP-44 address of the "abandon … about"
    // mnemonic.
    assert_eq!(
        derive_address(ABANDON, "", "m/44h/0h/0h/0/0", None, Network::Main).unwrap(),
        "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
    );
    let a = derive_address(ABANDON, "", "m/84h/1h/0h/0/0", None, Network::Test).unwrap();
    assert!(a.starts_with("tb1q"), "{a}");
    assert!(address_to_script(&a, Network::Test).is_ok());
    assert!(address_to_script(&a, Network::Main).is_err());
    let t = derive_address(ABANDON, "", "m/86h/1h/0h/0/0", None, Network::Test).unwrap();
    assert!(t.starts_with("tb1p"), "{t}");
    let l = derive_address(ABANDON, "", "m/44h/1h/0h/0/0", None, Network::Test).unwrap();
    assert!(l.starts_with('m') || l.starts_with('n'), "{l}");
    assert!(address_to_script("1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA", Network::Test).is_err());
    assert!(address_to_script("bc1qnotanaddress", Network::Main).is_err());
    assert_eq!(ScriptType::parse("Taproot"), Some(ScriptType::P2tr));
    // Round trips through the script, for each kind, and a P2WSH output.
    let pk = pubkey_of(&[0x42; 32]).unwrap();
    for kind in [
        ScriptType::P2pkh,
        ScriptType::P2shP2wpkh,
        ScriptType::P2wpkh,
        ScriptType::P2tr,
    ] {
        for net in [Network::Main, Network::Test] {
            let a = address(&pk, kind, net).unwrap();
            assert_eq!(
                address_to_script(&a, net).unwrap(),
                script_pubkey(&pk, kind).unwrap(),
                "{kind:?} {net}"
            );
        }
    }
    let wsh = alloc::format!("0020{}", "11".repeat(32));
    let a = script_to_address(&unhex(&wsh).unwrap(), Network::Main).unwrap();
    assert!(a.starts_with("bc1q") && a.len() == 62, "{a}");
    assert_eq!(script_to_address(&[0x6a, 0x01, 0x00], Network::Main), None);
}

// -- signed messages ---------------------------------------------------------------

/// Bitcoin Core's `rpc_signmessage.py` functional test (testnet): its
/// key, message and signature (RFC 6979, so deterministic).
const WIF: &str = "cUeKHd5orzT3mz8P9pxyREHfsWtVfgsfDjiZZBcjUBAaGk1BTj7N";
const MSG: &[u8] = b"This is just a test message";
const SIG: &str =
    "INbVnW4e6PeRmsv2Qgu8NuopvrVjkcxob+sX8OcZG0SALhWybUjzMLPdAsXI46YZGb0KQTRii+wWIQzRpG/U+S0=";

/// The key of a compressed testnet WIF (version 0xef, key, 0x01, checksum).
fn wif_key(wif: &str) -> [u8; 32] {
    let d = outscript::base58::decode(wif).unwrap();
    assert_eq!((d.len(), d[0], d[33]), (38, 0xef, 0x01));
    let chk = outscript::hash::dsha256(&d[..34]);
    assert_eq!(d[34..], chk[..4]);
    d[1..33].try_into().unwrap()
}

#[test]
fn bitcoin_core_message_vector() {
    let k = wif_key(WIF);
    let pk = pubkey_of(&k).unwrap();
    let addr = address(&pk, ScriptType::P2pkh, Network::Test).unwrap();
    assert_eq!(addr, "mpLQjfK79b7CCV4VMJWEWAj5Mpx8Up5zxB");
    assert_eq!(
        verify_message(&addr, SIG, MSG, Network::Test).unwrap(),
        ScriptType::P2pkh
    );
    assert_eq!(sign_message(&k, MSG, ScriptType::P2pkh).unwrap(), SIG);
    // The same key's segwit addresses under the compressed-P2PKH header
    // (Electrum's and Trezor's convention).
    for kind in [ScriptType::P2wpkh, ScriptType::P2shP2wpkh] {
        let a = address(&pk, kind, Network::Test).unwrap();
        assert_eq!(verify_message(&a, SIG, MSG, Network::Test).unwrap(), kind);
    }
    // Another message, another network, another signer: refused.
    assert!(verify_message(&addr, SIG, b"This is just a test messagf", Network::Test).is_err());
    assert!(verify_message(&addr, SIG, MSG, Network::Main).is_err());
    let other = address(
        &pubkey_of(&[7; 32]).unwrap(),
        ScriptType::P2pkh,
        Network::Test,
    )
    .unwrap();
    assert!(matches!(
        check_message(
            &other,
            SIG,
            core::str::from_utf8(MSG).unwrap(),
            Network::Test
        ),
        Err(Error::Mismatch { .. })
    ));
}

#[test]
fn bip137_headers_round_trip() {
    let k = [0x42; 32];
    let pk = pubkey_of(&k).unwrap();
    for kind in [
        ScriptType::P2pkh,
        ScriptType::P2shP2wpkh,
        ScriptType::P2wpkh,
    ] {
        let sig = sign_message(&k, b"hello", kind).unwrap();
        let a = address(&pk, kind, Network::Main).unwrap();
        assert_eq!(
            verify_message(&a, &sig, b"hello", Network::Main).unwrap(),
            kind
        );
    }
    // A P2WPKH header does not verify for the P2PKH address, nor for the
    // P2SH-P2WPKH one.
    let sig = sign_message(&k, b"hello", ScriptType::P2wpkh).unwrap();
    for kind in [ScriptType::P2pkh, ScriptType::P2shP2wpkh] {
        let a = address(&pk, kind, Network::Main).unwrap();
        assert!(verify_message(&a, &sig, b"hello", Network::Main).is_err());
    }
    assert!(sign_message(&k, b"x", ScriptType::P2tr).is_err());
    // Taproot addresses have no BIP-137 form; a truncated signature is
    // malformed.
    let tr = address(&pk, ScriptType::P2tr, Network::Main).unwrap();
    assert!(matches!(
        verify_message(&tr, &sig, b"hello", Network::Main),
        Err(Error::Unsupported(_))
    ));
    let a = address(&pk, ScriptType::P2pkh, Network::Main).unwrap();
    assert!(verify_message(&a, &sig[..80], b"hello", Network::Main).is_err());
}

// -- the scenario checks -----------------------------------------------------------

#[test]
fn scenario_checks() {
    assert_eq!(check_mnemonic(ABANDON).unwrap(), 12);
    assert!(check_mnemonic("abandon abandon").is_err());
    check_address(
        ABANDON,
        "",
        "m/84h/0h/0h/0/0",
        "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
        Network::Main,
    )
    .unwrap();
    let e = check_address(
        ABANDON,
        "x",
        "m/84h/0h/0h/0/0",
        "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
        Network::Main,
    )
    .unwrap_err();
    assert!(matches!(e, Error::Mismatch { .. }), "{e}");
    check_address_as(
        ABANDON,
        "",
        "m/84h/0h/0h/0/0",
        "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA",
        Network::Main,
        Some(ScriptType::P2pkh),
    )
    .unwrap_err();
    // BIP-84's account zpub, and the same key as an xpub.
    let zpub = "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs";
    assert_eq!(check_xpub(ABANDON, "", "m/84h/0h/0h", zpub).unwrap(), ZPUB);
    let x = derive_key(ABANDON, "", "m/84h/0h/0h")
        .unwrap()
        .neuter()
        .encode(XPUB);
    assert_eq!(check_xpub(ABANDON, "", "m/84h/0h/0h", &x).unwrap(), XPUB);
    let e = check_xpub(ABANDON, "", "m/84h/0h/1h", zpub).unwrap_err();
    assert!(e.to_string().contains("zpub"), "{e}");
    assert_eq!(last_word("signature: abc"), "abc");
    assert_eq!(Network::parse("signet"), Some(Network::Test));
}

#[test]
fn regtest_addresses_use_bcrt() {
    // The same key on testnet and regtest: one witness program, two
    // prefixes (and checksums).
    let m = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    let test = derive_address(m, "", "m/84h/1h/0h/0/0", None, Network::Test).unwrap();
    let reg = derive_address(m, "", "m/84h/1h/0h/0/0", None, Network::Regtest).unwrap();
    let body = |a: &str, hrp: &str| a.strip_prefix(hrp).map(|r| r[..r.len() - 6].to_string());
    assert!(
        test.starts_with("tb1q") && reg.starts_with("bcrt1q"),
        "{test} {reg}"
    );
    assert_eq!(body(&test, "tb1"), body(&reg, "bcrt1"));
    check_address(m, "", "m/84h/1h/0h/0/0", &reg, Network::Regtest).unwrap();
    let tr = derive_address(m, "", "m/86h/1h/0h/0/0", None, Network::Regtest).unwrap();
    assert!(tr.starts_with("bcrt1p"), "{tr}");
    assert_eq!(Network::parse("regtest"), Some(Network::Regtest));
}

#[test]
fn the_abandon_mnemonic_has_the_bip84_vector_fingerprint() {
    let abandon = "abandon abandon abandon abandon abandon abandon \
                   abandon abandon abandon abandon abandon about";
    super::check_fingerprint(abandon, "", "73C5DA0A").unwrap();
    super::check_fingerprint(abandon, "", "[73C5DA0A]").unwrap();
    assert!(super::check_fingerprint(abandon, "TREZOR", "73c5da0a").is_err());
}
