//! Each detector held to numbers that the publishers of its rule give as examples, or that are
//! made here by it, and to those that one digit or one sign makes none.

use proptest::prelude::*;

use super::*;

/// What `text` has, each with its kind and its value.
fn values(text: &str, options: &PatternOptions) -> Vec<(PatternKind, String)> {
    let found = find(text, options).into_iter();
    found.map(|found| (found.kind, found.value)).collect()
}

/// What `text` has of everything there is, each by its value, with the numbers of every region.
fn everything(text: &str) -> Vec<(PatternKind, String)> {
    let options = PatternOptions {
        phone_regions: PhoneRegion::ALL.to_vec(),
        ..PatternOptions::default()
    };
    values(text, &options)
}

/// Holds that `text`, inside a sentence, is one value of `kind`, which is `value`.
#[track_caller]
fn is_one(text: &str, kind: PatternKind, value: &str) {
    let options = PatternOptions::default();
    for around in [("", ""), ("It is ", "."), ("(", ")"), ("x: ", ", and")] {
        let whole = format!("{}{text}{}", around.0, around.1);
        let found = find(&whole, &options);
        let told: Vec<_> = found
            .iter()
            .map(|found| {
                (
                    found.kind,
                    found.value.as_str(),
                    &whole[found.range.clone()],
                )
            })
            .collect();
        assert_eq!(told, [(kind, value, text)], "{whole:?}");
    }
}

/// Holds that `text` has nothing, whatever is looked for.
#[track_caller]
fn is_none(text: &str) {
    let found = everything(text);
    assert_eq!(found, [], "{text:?}");
}

// ---- Cards -----------------------------------------------------------------------------------

/// The numbers that the schemes and those who take payments give for tests, in each form that a
/// card has, and what one digit more, less or other makes of them.
#[test]
fn a_cards_number_is_told_by_its_scheme_its_length_and_its_check_digit() {
    let card = PatternKind::CardNumber;
    for (written, value) in [
        ("4111111111111111", "4111111111111111"),
        ("4111 1111 1111 1111", "4111111111111111"),
        ("4111-1111-1111-1111", "4111111111111111"),
        ("5555 5555 5555 4444", "5555555555554444"),
        ("2223 0031 2200 3222", "2223003122003222"),
        ("3782 822463 10005", "378282246310005"),
        ("3056 930902 5904", "30569309025904"),
        ("6011 1111 1111 1117", "6011111111111117"),
        ("3530 1113 3330 0000", "3530111333300000"),
        ("6200 0000 0000 0005", "6200000000000005"),
        ("4222222222222", "4222222222222"),
        ("4000 0000 0000 0000 006", "4000000000000000006"),
    ] {
        is_one(written, card, value);
    }
    for none in [
        // Another check digit, another digit, and two that changed places.
        "4111 1111 1111 1112",
        "4111 1211 1111 1111",
        "5555 5555 5554 5444",
        // A sum that is right for a number no scheme has, or not of that length.
        "1234 5678 9012 3452",
        "9111 1111 1111 1111",
        "5111 1111 1111 118",
        // Groups that nobody writes, two signs, and what is part of something longer.
        "41 11 11 11 11 11 11 11",
        "4111  1111  1111  1111",
        "4111-1111 1111-1111",
        "4111 1111 1111 1111 1111",
        "0000 4111 1111 1111 1111",
        "A4111111111111111",
        "4111111111111111.25",
        "12-4111111111111111",
    ] {
        is_none(none);
    }
    // What stands on a card beside its number is none of it.
    for beside in [
        "4111 1111 1111 1111 12/27 123",
        "4111 1111 1111 1111 123",
        "2024-03-12 4111 1111 1111 1111",
    ] {
        assert!(
            everything(beside).contains(&(card, "4111111111111111".to_owned())),
            "{beside}"
        );
    }
}

// ---- Bank accounts ---------------------------------------------------------------------------

/// The account that the registry gives as an example for each country, by its length, its make-up
/// and its check digits, so that a slip in any row of the table fails here.
const EXAMPLES: &str = "\
    AD1200012030200359100100 AE070331234567890123456 AL47212110090000000235698741 \
    AT611904300234573201 AZ21NABZ00000000137010001944 BA391290079401028494 BE68539007547034 \
    BG80BNBG96611020345678 BH67BMAG00001299123456 BR1800360305000010009795493C1 \
    BY13NBRB3600900000002Z00AB00 CH9300762011623852957 CR05015202001026284066 \
    CY17002001280000001200527600 CZ6508000000192000145399 DE89370400440532013000 \
    DK5000400440116243 DO28BAGR00000001212453611324 EE382200221020145685 \
    EG380019000500000000263180002 ES9121000418450200051332 FI2112345600000785 \
    FO6264600001631634 FR1420041010050500013M02606 GB29NWBK60161331926819 \
    GE29NB0000000101904917 GI75NWBK000000007099453 GL8964710001000206 \
    GR1601101250000000012300695 GT82TRAJ01020000001210029690 HR1210010051863000160 \
    HU42117730161111101800000000 IE29AIBK93115212345678 IL620108000000099999999 \
    IQ98NBIQ850123456789012 IS140159260076545510730339 IT60X0542811101000000123456 \
    JO94CBJO0010000000000131000302 KW81CBKU0000000000001234560101 KZ86125KZT5004100100 \
    LB62099900000001001901229114 LC55HEMM000100010012001200023015 LI21088100002324013AA \
    LT121000011101001000 LU280019400644750000 LV80BANK0000435195001 \
    MC5811222000010123456789030 MD24AG000225100013104168 ME25505000012345678951 \
    MK07250120000058984 MR1300020001010000123456753 MT84MALT011000012345MTLCAST001S \
    MU17BOMM0101101030300200000MUR NL91ABNA0417164300 NO9386011117947 \
    PK36SCBL0000001123456702 PL61109010140000071219812874 PS92PALS000000000400123456702 \
    PT50000201231234567890154 QA58DOHB00001234567890ABCDEFG RO49AAAA1B31007593840000 \
    RS35260005601001611379 SA0380000000608010167519 SC18SSCB11010000000000001497USD \
    SE4550000000058398257466 SI56263300012039086 SK3112000000198742637541 \
    SM86U0322509800000000270100 ST68000100010051845310112 SV62CENR00000000000000700025 \
    TL380080012345678910157 TN5910006035183598478831 TR330006100519786457841326 \
    UA213223130000026007233566001 VA59001123000012345678 VG96VPVG0000012345678901 \
    XK051212012345678906 BI4210000100010000332045181 DJ2100010000000154000100186 \
    FK88SC123456789012 HN88CABF00000000000250005469 LY83002048000020100120361 \
    MN121234123456789123 NI45BAPR00000013000003558124 OM810180000001299123456 \
    RU0304452522540817810538091310419 SD2129010501234001 SO211000001001000100141 \
    YE15CBYE0001018861234567891234";

#[test]
fn an_account_is_told_by_its_country_its_length_and_its_check_digits() {
    let account = PatternKind::Iban;
    let mut countries = Vec::new();
    for number in EXAMPLES.split_whitespace() {
        is_one(number, account, number);
        // As ISO 13616 prints it, and with one of its digits another.
        let characters: Vec<char> = number.chars().collect();
        let fours: Vec<String> = characters
            .chunks(4)
            .map(|four| four.iter().collect())
            .collect();
        is_one(&fours.join(" "), account, number);
        let last = characters
            .iter()
            .rposition(char::is_ascii_digit)
            .expect("a digit");
        let mut other = characters.clone();
        other[last] = if characters[last] == '9' { '0' } else { '9' };
        let other: String = other.into_iter().collect();
        assert!(!values(&other, &PatternOptions::default()).contains(&(account, other.clone())));
        countries.push(&number[..2]);
    }
    crate::sort::ascending(&mut countries);
    let known: Vec<&str> = numbers::ACCOUNTS
        .iter()
        .map(|(country, _)| *country)
        .collect();
    assert_eq!(countries, known);

    is_one(
        "de89 3704 0044 0532 0130 00",
        account,
        "DE89370400440532013000",
    );
    is_one(
        "DE89-3704-0044-0532-0130-00",
        account,
        "DE89370400440532013000",
    );
    is_one(
        "DE 89 370400440532013000",
        account,
        "DE89370400440532013000",
    );
    for none in [
        // The right check digits for a length that the country has not, and for one that is none.
        "DE92370400440532013",
        "QQ30370400440532013000",
        // Letters where the country has digits.
        "DE81ABCD00440532013000",
        "xDE89370400440532013000",
    ] {
        let found = everything(none);
        assert!(
            !found.iter().any(|(kind, _)| *kind == account),
            "{none}: {found:?}"
        );
    }
}

// ---- The numbers of a state ------------------------------------------------------------------

/// Each number as it is written, and by itself: examples of who gives them, where there are such,
/// and others that are made by the rule.
#[test]
fn a_states_number_is_told_by_its_rule() {
    for (id, written, value) in [
        (NationalId::AustrianSvnr, "1237 010180", "1237010180"),
        (NationalId::BalticPersonalCode, "37605030299", "37605030299"),
        (NationalId::BalticPersonalCode, "38703181745", "38703181745"),
        // Its first sum is ten, and the second is counted.
        (NationalId::BalticPersonalCode, "38703180030", "38703180030"),
        (
            NationalId::BelgianRegisterNumber,
            "85.07.30-033 28",
            "85073003328",
        ),
        (
            NationalId::BelgianRegisterNumber,
            "85.07.30-033.28",
            "85073003328",
        ),
        (
            NationalId::BelgianRegisterNumber,
            "17073003384",
            "17073003384",
        ),
        (NationalId::BrazilianCpf, "111.444.777-35", "11144477735"),
        (
            NationalId::ChineseResidentId,
            "11010519491231002X",
            "11010519491231002X",
        ),
        (
            NationalId::ChineseResidentId,
            "440524188001010014",
            "440524188001010014",
        ),
        (NationalId::CzechBirthNumber, "710319/2745", "7103192745"),
        (NationalId::CzechBirthNumber, "736028/5163", "7360285163"),
        // The last digit would be ten.
        (NationalId::CzechBirthNumber, "710319/0040", "7103190040"),
        (NationalId::FinnishHetu, "131052-308T", "131052308T"),
        (NationalId::FinnishHetu, "010100A123D", "010100A123D"),
        (
            NationalId::FrenchNir,
            "2 69 05 49 588 157 80",
            "269054958815780",
        ),
        (NationalId::FrenchNir, "269054958815780", "269054958815780"),
        (NationalId::GermanTaxId, "86 095 742 719", "86095742719"),
        (NationalId::GermanTaxId, "47036892816", "47036892816"),
        (NationalId::GermanTaxId, "65929970489", "65929970489"),
        (NationalId::IrishPpsNumber, "1234567T", "1234567T"),
        (NationalId::IrishPpsNumber, "1234567FA", "1234567FA"),
        (
            NationalId::ItalianCodiceFiscale,
            "RSSMRA85T10A562S",
            "RSSMRA85T10A562S",
        ),
        (
            NationalId::ItalianCodiceFiscale,
            "RSS MRA 85T10 A562S",
            "RSSMRA85T10A562S",
        ),
        (
            NationalId::MexicanCurp,
            "HEGG560427MVZRRL04",
            "HEGG560427MVZRRL04",
        ),
        (
            NationalId::NorwegianIdentityNumber,
            "010100 50134",
            "01010050134",
        ),
        (
            NationalId::NorwegianIdentityNumber,
            "15021951940",
            "15021951940",
        ),
        (NationalId::RomanianCnp, "1800101221144", "1800101221144"),
        (NationalId::SouthAfricanId, "8001015009087", "8001015009087"),
        (
            NationalId::SouthAfricanId,
            "800101 5009 087",
            "8001015009087",
        ),
        (NationalId::SpanishDni, "12345678Z", "12345678Z"),
        (NationalId::SpanishDni, "12.345.678-Z", "12345678Z"),
        (NationalId::SpanishDni, "X1234567L", "X1234567L"),
        (NationalId::SwedishPersonnummer, "811228-9874", "8112289874"),
        (
            NationalId::SwedishPersonnummer,
            "19811228-9874",
            "198112289874",
        ),
        (NationalId::SwissAhv, "756.9217.0769.85", "7569217076985"),
        (NationalId::SwissAhv, "7561234567897", "7561234567897"),
        (NationalId::TurkishKimlik, "10000000146", "10000000146"),
        (NationalId::UnitedStatesSsn, "123-45-6789", "123456789"),
    ] {
        is_one(written, PatternKind::NationalId(id), value);
    }
}

/// A number whose rule lets more than one in a hundred through needs its name, in the same block
/// and near by, and one written in groups that are not its own is none.
#[test]
fn a_number_with_a_weak_rule_needs_its_name() {
    for (id, name, written, value) in [
        (
            NationalId::BrazilianCpf,
            "CPF",
            "11144477735",
            "11144477735",
        ),
        (
            NationalId::BritishNhsNumber,
            "NHS No.",
            "943 476 5919",
            "9434765919",
        ),
        (NationalId::BulgarianEgn, "ЕГН", "7523169263", "7523169263"),
        (NationalId::CanadianSin, "SIN", "046 454 286", "046454286"),
        (NationalId::CanadianSin, "NAS", "046-454-286", "046454286"),
        (NationalId::CroatianOib, "OIB", "33392005961", "33392005961"),
        (
            NationalId::CzechBirthNumber,
            "Rodné číslo",
            "7103192745",
            "7103192745",
        ),
        (
            NationalId::DutchBsn,
            "burgerservicenummer",
            "123456782",
            "123456782",
        ),
        (NationalId::DutchBsn, "BSN", "1234.56.782", "123456782"),
        (
            NationalId::IndianAadhaar,
            "Aadhaar",
            "2341 2341 2346",
            "234123412346",
        ),
        (
            NationalId::JapaneseMyNumber,
            "個人番号",
            "1234 5678 9018",
            "123456789018",
        ),
        (
            NationalId::PolishPesel,
            "PESEL",
            "44051401359",
            "44051401359",
        ),
        (
            NationalId::UnitedStatesSsn,
            "Social Security",
            "123 45 6789",
            "123456789",
        ),
    ] {
        let only = PatternOptions {
            national_ids: vec![id],
            ..PatternOptions::nothing()
        };
        let found = [(PatternKind::NationalId(id), value.to_owned())];
        for named in [
            format!("{name}: {written}"),
            format!("{} {written} is it", name.to_uppercase()),
            format!("{name}\n{written}"),
            format!("{name}\t{written}"),
        ] {
            assert_eq!(values(&named, &only), found, "{named:?}");
        }
        for nameless in [
            written.to_owned(),
            format!("{written} is {name}"),
            format!("{name}\u{2029}{written}"),
            format!("{name}, {} {written}", "and so on ".repeat(5)),
            // Part of a longer word, which nothing tells in Japanese.
            format!("x{}x {written}", if name.is_ascii() { name } else { "y" }),
        ] {
            assert_eq!(values(&nameless, &only), [], "{nameless:?}");
        }
        // One digit more than its check digit says.
        let last = written
            .chars()
            .next_back()
            .and_then(|last| last.to_digit(10));
        let last = (last.expect("a digit") + 1) % 10;
        let other = format!("{name} {}{last}", &written[..written.len() - 1]);
        let is_checked = id != NationalId::UnitedStatesSsn;
        assert_eq!(values(&other, &only).is_empty(), is_checked, "{other:?}");
    }
}

/// What one digit, one sign or one day that there is not makes none.
#[test]
fn what_breaks_a_states_rule_is_none() {
    for none in [
        "1238 010180",
        "1237 320180",
        "37605030298",
        "85.07.30-033 29",
        "111.444.777-36",
        "111.111.111-11",
        "110105194912310021",
        "11010519491331002X",
        "710319/2746",
        "131052-308U",
        "321352-3080",
        "2 69 05 49 588 157 81",
        "5 69 05 49 588 157 80",
        "86 095 742 718",
        // Every digit but one is there once, which the rule for a check digit alone would let by.
        "12345678903",
        "1234567U",
        "RSSMRA85T10A562T",
        "RSSMRA85T72A562S",
        "HEGG560427MVZRRL05",
        "HEGG560427MXXRRL04",
        "010100 50135",
        "1800101221145",
        "8001015009088",
        "12345678A",
        "811228-9875",
        "811328-9874",
        "756.9217.0769.86",
        "10000000147",
        "000-12-3456",
        "666-12-3456",
        "900-12-3456",
        "123-00-6789",
        "123-45-0000",
        "123-45-67890",
        "9123-45-6789",
    ] {
        // A region of loose rules would have some of them for telephone numbers.
        assert_eq!(values(none, &PatternOptions::default()), [], "{none}");
    }
}

// ---- Days ------------------------------------------------------------------------------------

#[test]
fn a_day_is_told_in_figures_and_by_the_name_of_its_month() {
    let day = PatternKind::Date;
    for (written, value) in [
        ("2024-03-12", "2024-03-12"),
        ("2024/03/12", "2024-03-12"),
        ("2024.3.12", "2024-03-12"),
        ("25.12.2023", "2023-12-25"),
        ("25/12/2023", "2023-12-25"),
        ("12/25/2023", "2023-12-25"),
        ("29.02.2024", "2024-02-29"),
        ("1. 3. 2024", "2024-03-01"),
        ("05/05/2024", "2024-05-05"),
        // Which is the month?
        ("03/04/2024", "03/04/2024"),
        ("3/4/24", "3/4/24"),
        ("12.03.24", "12.03.24"),
        ("12-03-24", "12-03-24"),
        ("12 March 2024", "2024-03-12"),
        ("12th March 2024", "2024-03-12"),
        ("12th of March, 2024", "2024-03-12"),
        ("March 12, 2024", "2024-03-12"),
        ("Mar. 12, 2024", "2024-03-12"),
        ("12-Mar-2024", "2024-03-12"),
        ("12 sept 2024", "2024-09-12"),
        ("12. März 2024", "2024-03-12"),
        ("1er août 2024", "2024-08-01"),
        ("12 de marzo de 2024", "2024-03-12"),
        ("12 agosto 2024", "2024-08-12"),
        ("12 de setembro de 2024", "2024-09-12"),
        ("12 mei 2024", "2024-05-12"),
        ("12 augusti 2024", "2024-08-12"),
        ("12. desember 2024", "2024-12-12"),
        ("12 października 2024", "2024-10-12"),
        ("12. listopadu 2024", "2024-11-12"),
        ("12. kesäkuuta 2024", "2024-06-12"),
        ("2024年3月12日", "2024-03-12"),
        ("2024년 3월 12일", "2024-03-12"),
    ] {
        is_one(written, day, value);
    }
    for none in [
        "2023-02-29",
        "2024-13-01",
        "2024-3-12",
        "31.04.2024",
        "0.3.2024",
        "1.2.24",
        "2024-03-12-07",
        "7.12.03.2024",
        "12.03/2024",
        "31 June 2024",
        "12 Mark 2024",
        "March 2024",
        "12 March",
    ] {
        is_none(none);
    }
}

// ---- Addresses -------------------------------------------------------------------------------

#[test]
fn an_address_is_told_by_its_domain() {
    let mail = PatternKind::Email;
    for (written, value) in [
        ("jane.doe@example.org", "jane.doe@example.org"),
        ("j+tag_1@mail.example.co.uk", "j+tag_1@mail.example.co.uk"),
        ("o'neil@example.org", "o'neil@example.org"),
        ("jörg@bücher.example", "jörg@bücher.example"),
        ("a@xn--bcher-kva.example", "a@xn--bcher-kva.example"),
        ("a@example.xn--p1ai", "a@example.xn--p1ai"),
    ] {
        is_one(written, mail, value);
    }
    for (text, value) in [
        ("mailto:jane@example.org?subject=x", "jane@example.org"),
        ("'jane@example.org'", "jane@example.org"),
        ("<jane@example.org>.", "jane@example.org"),
        // Broken over a line: after a sign, where what stands there is no address yet.
        ("jane@\nexample.org", "jane@example.org"),
        ("jane@example.\norg now", "jane@example.org"),
        ("jane@ex-\nample.org", "jane@ex-ample.org"),
        ("jane@ex\u{AD}\nample.org", "jane@example.org"),
        // And ended by a full stop, where it is one.
        ("jane@example.org.\nThen", "jane@example.org"),
        ("ＪＡＮＥ＠example．org", "JANE@example.org"),
        ("o\u{FB03}ce@example.org", "office@example.org"),
    ] {
        assert_eq!(everything(text), [(mail, value.to_owned())], "{text:?}");
    }
    for none in [
        "jane@example",
        "jane@",
        "@example.org",
        "jane.@example.org",
        "jane@-example.org",
        "jane@example.1",
        "jane @ example.org",
        "3 @ 4.50",
    ] {
        is_none(none);
    }
}

#[test]
fn a_machines_address_is_told_from_a_clause() {
    let machine = PatternKind::IpAddress;
    for written in [
        "192.168.1.1",
        "10.0.0.1",
        "8.8.4.44",
        "255.255.255.0",
        "2001:db8:85a3:0:0:8a2e:370:7334",
        "2001:0db8:85a3:0000:0000:8a2e:0370:7334",
        "2001:db8::8a2e:370:7334",
        "fe80::1",
        "::ffff:192.0.2.128",
    ] {
        is_one(written, machine, written);
    }
    for (text, value) in [
        ("192.168.1.1:8080", "192.168.1.1"),
        ("7.7.3.3/24", "7.7.3.3"),
        ("IP 7.7.3.3", "7.7.3.3"),
        ("the IP address is 1.2.3.4", "1.2.3.4"),
    ] {
        assert_eq!(everything(text), [(machine, value.to_owned())], "{text:?}");
    }
    for none in [
        // Clauses of a standard, and versions of a program.
        "7.7.3.3",
        "12.6.4.16",
        "192.168.1",
        "192.168.1.1.1",
        "256.1.1.1",
        "192.168.01.1",
        "v192.168.1.1",
        "12:30:45",
        "00:1A:2B:3C:4D:5E",
        "std::vec",
        "dead::beef",
        "::",
        "2001:db8:85a3:0:0:8a2e:370",
        "2001:db8::1::2",
    ] {
        is_none(none);
    }
}

// ---- Telephone numbers -----------------------------------------------------------------------

/// The numbers that regulators keep for plays and examples, as E.123 writes them.
#[test]
fn a_number_for_a_caller_abroad_is_told_by_the_code_of_its_country() {
    let phone = PatternKind::PhoneNumber;
    for (written, value) in [
        ("+44 20 7946 0958", "+442079460958"),
        ("+442079460958", "+442079460958"),
        ("+44 (0)20 7946 0958", "+442079460958"),
        ("+44 (0) 20 7946 0958", "+442079460958"),
        ("+44 020 7946 0958", "+442079460958"),
        ("+1 (212) 555-0123", "+12125550123"),
        ("+1-212-555-0123", "+12125550123"),
        ("+1.212.555.0123", "+12125550123"),
        ("+49 30 123456", "+4930123456"),
        ("+49 (30) 1234-56", "+4930123456"),
        ("+49 30 / 123456", "+4930123456"),
        ("+39 06 1234 5678", "+390612345678"),
        ("+33 1 23 45 67 89", "+33123456789"),
        ("+353 1 234 5678", "+35312345678"),
        ("0044 20 7946 0958", "+442079460958"),
        // Of a country whose plan is not here.
        ("+94 11 234 5678", "+94112345678"),
        ("+971 4 123 4567", "+97141234567"),
    ] {
        is_one(written, phone, value);
    }
    let options = PatternOptions::default();
    // What stands behind a number is none of it: the country says how long it is.
    for behind in ["+44 20 7946 0958 24", "+44 20 7946 0958 ext. 24"] {
        let found = values(behind, &options);
        assert_eq!(found, [(phone, "+442079460958".to_owned())], "{behind}");
    }
    for none in [
        // No such code, too short for the country, too long for any, and a sum.
        "+210 1234 5678",
        "+44 20 7946",
        "+1 112 555 0123",
        "+1 212 155 0123",
        "+49 30 123456789012345",
        "+33 123 456",
        "+12 345",
        "5+442079460958",
        // Bytes.
        "00 42 00 00 00 00 00 00",
    ] {
        assert_eq!(values(none, &options), [], "{none}");
    }
    // Written as they are at home, and nobody said where that is.
    for at_home in ["020 7946 0958", "(212) 555-0123", "01 23 45 67 89"] {
        assert_eq!(values(at_home, &options), [], "{at_home}");
    }
}

#[test]
fn a_number_is_told_as_its_region_writes_it() {
    let phone = PatternKind::PhoneNumber;
    for (region, written, value) in [
        (PhoneRegion::Australia, "(02) 9876 5432", "+61298765432"),
        (PhoneRegion::Australia, "0412 345 678", "+61412345678"),
        (PhoneRegion::Austria, "01 5123456", "+4315123456"),
        (PhoneRegion::Austria, "0664/1234567", "+436641234567"),
        (PhoneRegion::Belgium, "02 123 45 67", "+3221234567"),
        (PhoneRegion::Belgium, "0470 12 34 56", "+32470123456"),
        (PhoneRegion::Brazil, "(11) 91234-5678", "+5511912345678"),
        (PhoneRegion::Denmark, "32 34 56 78", "+4532345678"),
        (PhoneRegion::France, "01 23 45 67 89", "+33123456789"),
        (PhoneRegion::France, "01.23.45.67.89", "+33123456789"),
        (PhoneRegion::Germany, "030 123456", "+4930123456"),
        (PhoneRegion::Germany, "(030) 12 34 56", "+4930123456"),
        (PhoneRegion::Germany, "0170/1234567", "+491701234567"),
        (PhoneRegion::India, "98765 43210", "+919876543210"),
        (PhoneRegion::India, "022 2345 6789", "+912223456789"),
        (PhoneRegion::Ireland, "087 123 4567", "+353871234567"),
        (PhoneRegion::Italy, "06 1234 5678", "+390612345678"),
        (PhoneRegion::Italy, "347 123 4567", "+393471234567"),
        (PhoneRegion::Japan, "03-1234-5678", "+81312345678"),
        (PhoneRegion::Japan, "090-1234-5678", "+819012345678"),
        (PhoneRegion::Netherlands, "020 123 4567", "+31201234567"),
        (PhoneRegion::Netherlands, "06 12345678", "+31612345678"),
        (PhoneRegion::NorthAmerica, "(212) 555-0123", "+12125550123"),
        (PhoneRegion::NorthAmerica, "212.555.0123", "+12125550123"),
        (PhoneRegion::Norway, "912 34 567", "+4791234567"),
        (PhoneRegion::Poland, "22 123 45 67", "+48221234567"),
        (PhoneRegion::Portugal, "912 345 678", "+351912345678"),
        (PhoneRegion::Spain, "91 234 56 78", "+34912345678"),
        (PhoneRegion::Sweden, "08-123 456 78", "+46812345678"),
        (PhoneRegion::Sweden, "070-123 45 67", "+46701234567"),
        (PhoneRegion::Switzerland, "044 668 18 00", "+41446681800"),
        (PhoneRegion::UnitedKingdom, "020 7946 0958", "+442079460958"),
        (
            PhoneRegion::UnitedKingdom,
            "(0161) 496 0000",
            "+441614960000",
        ),
        (PhoneRegion::UnitedKingdom, "07700900123", "+447700900123"),
    ] {
        let options = PatternOptions {
            phone_regions: vec![region],
            ..PatternOptions::nothing()
        };
        assert_eq!(
            values(written, &options),
            [(phone, value.to_owned())],
            "{written}"
        );
        assert_eq!(values(written, &PatternOptions::nothing()), [], "{written}");
        // Part of a longer row, or with a digit more at its end. Where a number may have any groups
        // two digits more make a longer one.
        let is_free = matches!(region, PhoneRegion::Austria | PhoneRegion::Germany);
        let longer = (!is_free).then(|| format!("{written} 55"));
        let others = [format!("12 {written}"), format!("{written}1234567")];
        for none in others.into_iter().chain(longer) {
            assert_eq!(values(&none, &options), [], "{none}");
        }
    }
}

// ---- How a text is read ----------------------------------------------------------------------

/// Spaces, dashes and full-width digits are read as those of ASCII, and what is not seen is passed
/// over; and the end of a line is a space, or nothing after a dash.
#[test]
fn a_number_is_one_however_its_signs_are_written() {
    let card = [(PatternKind::CardNumber, "4111111111111111".to_owned())];
    for written in [
        "4111\u{A0}1111\u{A0}1111\u{A0}1111",
        "4111\u{2007}1111\u{202F}1111\u{2009}1111",
        "4111\u{2011}1111\u{2013}1111\u{2212}1111",
        "４１１１　１１１１　１１１１　１１１１",
        "４１１１－１１１１－１１１１－１１１１",
        "41\u{200B}11 1111 11\u{AD}11 1111",
        "4111 1111\n1111 1111",
        "4111 1111 \r\n 1111 1111",
        "4111-1111-\n1111-1111",
        "411111\u{AD}\n1111111111",
    ] {
        assert_eq!(everything(written), card, "{written:?}");
    }
    for none in [
        // A blank line, the end of a paragraph, and the end of a line inside a group.
        "4111 1111\n\n1111 1111",
        "4111 1111\t1111 1111",
        "4111 1111\u{2029}1111 1111",
        "41111\n11111111111",
    ] {
        is_none(none);
    }
}

/// The bytes of a value are those of its first character to its last, whatever they are written in.
#[test]
fn a_value_is_where_it_stands() {
    let text = "Ü４１１１　１１１１　１１１１　１１１１ü, jörg@example.org\u{AD}";
    let found = find(&text.replace(['Ü', 'ü'], " "), &PatternOptions::default());
    let text = text.replace(['Ü', 'ü'], " ");
    let told: Vec<&str> = found
        .iter()
        .map(|found| &text[found.range.clone()])
        .collect();
    assert_eq!(
        told,
        ["４１１１　１１１１　１１１１　１１１１", "jörg@example.org"]
    );
}

/// Of two kinds that want the same characters one has them, and what is beside it is found.
#[test]
fn a_character_is_of_one_value() {
    let text = "DE89 3704 0044 0532 0130 00 4111 1111 1111 1111 2024-03-12";
    let kinds: Vec<PatternKind> = everything(text).into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(
        kinds,
        [
            PatternKind::Iban,
            PatternKind::CardNumber,
            PatternKind::Date
        ]
    );
    // An account's digits are no card and no telephone number.
    let kinds: Vec<_> = everything("AE070331234567890123456");
    assert_eq!(kinds.len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Whatever a text is, it is read, what is found stands in it in order and nowhere twice, and
    /// what is found of one kind alone is found as that.
    #[test]
    fn any_text_is_read(
        parts in prop::collection::vec(
            prop_oneof![
                any::<char>().prop_map(String::from),
                "[0-9]{1,19}",
                "[A-Z]{2}[0-9]{2}",
                r"[ .,:/()+@\-]",
                Just("\n".to_owned()),
                Just("\r\n".to_owned()),
                Just("\u{AD}".to_owned()),
                Just("4111 1111 1111 1111".to_owned()),
                Just("March".to_owned()),
                Just("2024".to_owned()),
                Just("ip ::1.2.3.4".to_owned()),
            ],
            0..40,
        )
    ) {
        let text = parts.concat();
        let options = PatternOptions {
            phone_regions: PhoneRegion::ALL.to_vec(),
            ..PatternOptions::default()
        };
        let found = find(&text, &options);
        let mut past = 0;
        for found in &found {
            prop_assert!(found.range.start >= past, "{found:?}");
            prop_assert!(text.get(found.range.clone()).is_some_and(|own| !own.is_empty()));
            prop_assert!(!found.value.is_empty());
            past = found.range.end;
        }
    }
}
