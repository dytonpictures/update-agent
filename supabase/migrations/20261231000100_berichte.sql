create schema ua_privat;
revoke all on schema ua_privat from public, anon, authenticated;

create table ua_privat.berichte (
  eingang timestamptz not null default now(),
  beleg text primary key check (beleg ~ '^[0-9a-f]{64}$'),
  kennung text not null check (kennung ~ '^[0-9a-f]{64}$'),
  gruppe text check (gruppe ~ '^(winget|windows|office|choco|agent):(0x[89A-F][0-9A-F]{7}|konfiguration|zeitlimit|zugriff)$'),
  bericht text not null check (octet_length(bericht) between 1 and 32768)
);
create index on ua_privat.berichte (gruppe, eingang, kennung);
create index on ua_privat.berichte (eingang);
create index on ua_privat.berichte (kennung, eingang);

-- Dauerhaft nur die Zuordnung zum Issue und die Zähler beim Erreichen der Schwelle.
create table ua_privat.gruppen (
  gruppe text primary key,
  erreicht timestamptz not null default now(),
  meldungen integer not null,
  kennungen integer not null check (kennungen >= 3),
  reserviert timestamptz,
  ticket uuid,
  issue bigint unique check (issue > 0)
);
alter table ua_privat.berichte enable row level security;
alter table ua_privat.gruppen enable row level security;

create function public.ua_eingang(p_beleg text, p_kennung text, p_gruppe text, p_bericht text)
returns boolean language plpgsql security definer set search_path = '' as $$
begin
  -- Kurze, serialisierte Transaktion für exakte Zählung bei parallelen Meldungen.
  perform pg_advisory_xact_lock(60105201);
  if exists (select from ua_privat.berichte where beleg = p_beleg) then
    return true;
  end if;
  if (select count(*) from ua_privat.berichte where eingang > now() - interval '1 hour' and kennung = p_kennung) >= 10
    or (select count(*) from ua_privat.berichte) >= 8000
    or (select count(*) from ua_privat.berichte where eingang > now() - interval '1 hour') >= 500 then
    return false;
  end if;
  insert into ua_privat.berichte(beleg, kennung, gruppe, bericht)
    values (p_beleg, p_kennung, p_gruppe, p_bericht);
  if p_gruppe is not null then
    insert into ua_privat.gruppen(gruppe, meldungen, kennungen)
      select p_gruppe, count(*), count(distinct kennung)
      from ua_privat.berichte
      where gruppe = p_gruppe and eingang >= now() - interval '720 hours'
      having count(distinct kennung) >= 3
      on conflict do nothing;
  end if;
  return true;
end $$;

-- Nur der geschützte Worker darf reservieren. Keine Rohdaten verlassen die Datenbank.
create function public.ua_abholen()
returns jsonb language plpgsql security definer set search_path = '' as $$
declare ergebnis jsonb;
begin
  delete from ua_privat.berichte where eingang < now() - interval '720 hours';
  with kandidat as (
    select gruppe from ua_privat.gruppen
    where issue is null and (reserviert is null or reserviert < now() - interval '20 minutes')
    order by erreicht, gruppe limit 1 for update skip locked
  )
  update ua_privat.gruppen g set reserviert = now(), ticket = gen_random_uuid()
    from kandidat k where g.gruppe = k.gruppe
    returning jsonb_build_object('gruppe', g.gruppe, 'meldungen', g.meldungen,
      'kennungen', g.kennungen, 'ticket', g.ticket) into ergebnis;
  return ergebnis;
end $$;

create function public.ua_zuordnen(p_ticket uuid, p_issue bigint)
returns boolean language plpgsql security definer set search_path = '' as $$
begin
  update ua_privat.gruppen set issue = p_issue
    where ticket = p_ticket and (issue is null or issue = p_issue) and p_issue > 0;
  return found;
end $$;

revoke all on function public.ua_eingang(text,text,text,text), public.ua_abholen(),
  public.ua_zuordnen(uuid,bigint) from public, anon, authenticated;
grant execute on function public.ua_eingang(text,text,text,text), public.ua_abholen(),
  public.ua_zuordnen(uuid,bigint) to service_role;
