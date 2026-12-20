//! gaps8 #16: ordering by a related model's column via `.order_by(FK.to(col.asc()))`
//! (and `.desc()`, multi-hop chains, nullable FKs, and DB-level LIMIT/OFFSET pagination).

use serde::{Deserialize, Serialize};
use umbral::orm::ForeignKey;
use umbral::prelude::*;

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "ord_country")]
struct Country {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "ord_account")]
struct Account {
    pub id: i64,
    pub full_name: String,
    pub country: ForeignKey<Country>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "ord_membership")]
struct Membership {
    pub id: i64,
    pub role: String,
    pub account: ForeignKey<Account>,
    pub sponsor: Option<ForeignKey<Account>>,
}

#[tokio::test]
async fn order_by_related_single_hop_multi_hop_nullable_and_paginated() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();
    let _app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<Country>()
        .model::<Account>()
        .model::<Membership>()
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    let kenya = Country::objects()
        .save(Country {
            id: 0,
            name: "Kenya".into(),
        })
        .await
        .unwrap();
    let brazil = Country::objects()
        .save(Country {
            id: 0,
            name: "Brazil".into(),
        })
        .await
        .unwrap();
    let japan = Country::objects()
        .save(Country {
            id: 0,
            name: "Japan".into(),
        })
        .await
        .unwrap();

    let zara = Account::objects()
        .save(Account {
            id: 0,
            full_name: "Zara".into(),
            country: ForeignKey::new(brazil.id),
        })
        .await
        .unwrap();
    let alice = Account::objects()
        .save(Account {
            id: 0,
            full_name: "Alice".into(),
            country: ForeignKey::new(kenya.id),
        })
        .await
        .unwrap();
    let mike = Account::objects()
        .save(Account {
            id: 0,
            full_name: "Mike".into(),
            country: ForeignKey::new(japan.id),
        })
        .await
        .unwrap();

    let m_zara = Membership::objects()
        .save(Membership {
            id: 0,
            role: "zara-role".into(),
            account: ForeignKey::new(zara.id),
            sponsor: Some(ForeignKey::new(mike.id)),
        })
        .await
        .unwrap();
    let m_alice = Membership::objects()
        .save(Membership {
            id: 0,
            role: "alice-role".into(),
            account: ForeignKey::new(alice.id),
            sponsor: None,
        })
        .await
        .unwrap();
    let m_mike = Membership::objects()
        .save(Membership {
            id: 0,
            role: "mike-role".into(),
            account: ForeignKey::new(mike.id),
            sponsor: Some(ForeignKey::new(alice.id)),
        })
        .await
        .unwrap();

    // 1. Single-hop ASC: Alice, Mike, Zara.
    let asc = Membership::objects()
        .order_by(membership::ACCOUNT.to(account::FULL_NAME.asc()))
        .fetch()
        .await
        .unwrap();
    let asc_roles: Vec<&str> = asc.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(asc_roles, vec!["alice-role", "mike-role", "zara-role"]);

    // 2. Single-hop DESC: Zara, Mike, Alice.
    let desc = Membership::objects()
        .order_by(membership::ACCOUNT.to(account::FULL_NAME.desc()))
        .fetch()
        .await
        .unwrap();
    let desc_roles: Vec<&str> = desc.iter().map(|m| m.role.as_str()).collect();
    assert_eq!(desc_roles, vec!["zara-role", "mike-role", "alice-role"]);

    // 3. Paginated in SQL with LIMIT + OFFSET (page 2 of size 1 → Mike).
    let page2 = Membership::objects()
        .order_by(membership::ACCOUNT.to(account::FULL_NAME.asc()))
        .limit(1)
        .offset(1)
        .fetch()
        .await
        .unwrap();
    assert_eq!(page2.len(), 1);
    assert_eq!(page2[0].id, m_mike.id);

    // 4. Multi-hop ordering: Membership -> Account -> Country.name ASC
    //    Brazil (Zara), Japan (Mike), Kenya (Alice).
    let by_country = Membership::objects()
        .order_by(membership::ACCOUNT.to(account::COUNTRY.to(country::NAME.asc())))
        .fetch()
        .await
        .unwrap();
    let country_ids: Vec<i64> = by_country.iter().map(|m| m.id).collect();
    assert_eq!(country_ids, vec![m_zara.id, m_mike.id, m_alice.id]);

    // 5. Combined with related filter + nullable FK related ordering (DESC puts non-null first in SQLite: Mike, Alice, NULL).
    let by_sponsor = Membership::objects()
        .order_by(membership::SPONSOR.to(account::FULL_NAME.desc()))
        .fetch()
        .await
        .unwrap();
    assert_eq!(by_sponsor.len(), 3);
    assert_eq!(by_sponsor[0].id, m_zara.id); // sponsor = Mike
    assert_eq!(by_sponsor[1].id, m_mike.id); // sponsor = Alice
    assert_eq!(by_sponsor[2].id, m_alice.id); // sponsor = NULL
}
