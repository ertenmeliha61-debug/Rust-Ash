//! What `docs/data.md` promises about files.

use ash::prelude::*;
use ash_data::table::{self, Export, Format, Import};

resource! {
    pub Product, domain: Shop, data_layer: Ets, authorizers: [PolicyAuthorizer];
    attributes {
        uuid_primary_key :id
        attribute :name, :string, public?: true, allow_nil?: false, constraints: [max_length: 40],
            labels: [ko: "상품명", en: "Name", zh_TW: "品名"]
        attribute :code, :string, public?: true, labels: [ko: "코드", en: "Code"]
        attribute :price, :decimal, public?: true, constraints: [min: 0], labels: [ko: "가격", en: "Price"]
        attribute :stock, :integer, public?: true, default: 0
        attribute :sold_on, :date, public?: true
        attribute :packed_at, :utc_datetime, public?: true
        attribute :fresh, :boolean, public?: true
        attribute :cost, :decimal, public?: true
        attribute :secret, :string, public?: true, sensitive?: true
    }
    calculations { calculate :total, :decimal, expr(price * stock), public?: true }
    actions { defaults [:read, create: :*] }
    policies { policy always() { authorize_if always() } }
    field_policies {
        field_policy :cost { authorize_if expr(^actor(:admin) == true) }
        field_policy :* { authorize_if always() }
    }
}
domain! { pub Shop; resources { resource Product } }

const FIELDS: [&str; 7] = ["name", "code", "price", "stock", "sold_on", "packed_at", "fresh"];
fn all(name: &str) -> Vec<Record> {
    let query = Query::new(Product).filter(expr!(name == ^name)).sort("price");
    ash::read(query, ()).unwrap().into_records()
}

#[test]
fn files_go_out_and_come_back() {
    let input = map! {
        name: "=HYPERLINK(\"http://evil\")", code: "007", price: "1234567.80", stock: 12, sold_on: "2027-01-31",
        packed_at: "2027-01-31T15:30:00Z", fresh: true, cost: "1", secret: "x",
    };
    ash::create_input(Product, input, ()).unwrap();
    let name = "=HYPERLINK(\"http://evil\")";
    let query = || Query::new(Product).filter(expr!(name == ^name));

    let write = |format: Format| {
        let mut file = vec![];
        let export = Export::new(query()).fields(FIELDS).language("ko").timezone("Asia/Seoul");
        assert_eq!(export.write(format, &mut file).unwrap(), 1);
        file
    };
    let text = String::from_utf8(write(Format::Csv)).unwrap();
    assert_eq!(
        text,
        "\u{feff}상품명,코드,가격,stock,sold_on,packed_at,fresh\n\
         \"'=HYPERLINK(\"\"http://evil\"\")\",007,1234567.80,12,2027-01-31,2027-02-01T00:30:00+09:00,true\n"
    );
    for (format, file) in [(Format::Csv, text.into_bytes()), (Format::Xlsx, write(Format::Xlsx))] {
        let import = Import::new(Product, "create").timezone("Asia/Seoul");
        let report = import.read(format, &file[..]).unwrap();
        assert_eq!((report.created, &report.problems[..]), (1, &[][..]), "{format:?}");
    }
    let records = all(name);
    assert_eq!(records.len(), 3);
    for record in &records {
        for field in FIELDS {
            assert!(record[field].loose_eq(&records[0][field]), "{field}: {:?}", record[field]);
        }
    }

    // Without a choice, it is what everybody may see. Calculations can be asked for.
    let mut file = vec![];
    table::export(query().limit(1), Format::Csv, &mut file).unwrap();
    let header = String::from_utf8(file).unwrap().lines().next().unwrap().to_owned();
    assert!(header.contains("code") && !header.contains("secret") && !header.contains("cost"));
    let export = || Export::new(query()).fields(["cost", "total"]).without_bom();
    let mut file = vec![];
    let admin = opts! { actor: map! { admin: true }, authorize: true };
    export().opts(admin).limit(5).write(Format::Csv, &mut file).unwrap();
    assert!(file.starts_with(b"cost,total\n"));
    let error = export().limit(2).write(Format::Csv, std::io::sink()).unwrap_err();
    assert!(error.to_string().contains("more than 2 records"), "{error}");
    assert!(Export::new(Product).fields(["nope"]).write(Format::Csv, std::io::sink()).is_err());
}

#[test]
fn problems_have_a_row_and_a_column() {
    let file = "품명,品名,Price,fresh,sold_on\n\
                x,Soap,1,yes,2027-01-01\n";
    let import = |file: &str| table::import(Product, "create", file.as_bytes(), Format::Csv, ());
    let report = import(file).unwrap();
    assert_eq!((report.rows, report.created), (1, 0));
    assert_eq!((report.problems[0].row, report.problems[0].column.as_deref()), (1, Some("품명")));

    let file = "品名,Price,fresh,sold_on\n\
                Soap,1,yes,2027-01-01\n\
                Soap,-1,perhaps,\n\
                ,3,,yesterday\n\n";
    let report = import(file).unwrap();
    assert_eq!((report.rows, report.created, all("Soap").len()), (3, 0, 0));
    let mut found: Vec<(usize, &str)> =
        report.problems.iter().map(|p| (p.row, p.column.as_deref().unwrap_or_default())).collect();
    found.sort();
    assert_eq!(found, [(3, "Price"), (3, "fresh"), (4, "sold_on"), (4, "品名")]);
    let price = report.problems.iter().find(|p| p.column.as_deref() == Some("Price")).unwrap();
    assert_eq!(price.message, "must be greater than or equal to 0");

    let report = Import::new(Product, "create").dry_run().read(Format::Csv, file.as_bytes());
    assert_eq!(report.unwrap().problems.len(), 4);
    let import = Import::new(Product, "create").keep_valid();
    assert_eq!(import.read(Format::Csv, file.as_bytes()).unwrap().created, 1);
    assert_eq!(all("Soap").len(), 1);

    let refused = |import: Import, file: &[u8], format: Format| {
        import.read(format, file).unwrap_err().to_string()
    };
    let new = || Import::new(Product, "create");
    assert!(refused(new().limit(2), file.as_bytes(), Format::Csv).contains("more than 2 rows"));
    assert!(refused(new().max_bytes(5), file.as_bytes(), Format::Csv).contains("larger than 5"));
    assert!(refused(new(), b"name\n\xb0\xa1", Format::Csv).contains("CSV UTF-8"));
    assert!(refused(new(), file.as_bytes(), Format::Xlsx).contains("no Excel file"));
}
