-- Freigabe über die unveränderliche Benutzer-ID aus Supabase Auth.
create table ua_privat.leserechte (
  konto uuid primary key,
  einzelberichte boolean not null default false
);
alter table ua_privat.leserechte enable row level security;
revoke all on ua_privat.leserechte from public, anon, authenticated;

-- PostgREST setzt die Claims des geprüften JWT pro Anfrage.
create function ua_privat.leserecht() returns boolean
language plpgsql stable security invoker set search_path = '' as $$
declare details boolean;
begin
  select einzelberichte into details from ua_privat.leserechte
    where konto = (nullif(current_setting('request.jwt.claims', true),'')::jsonb->>'sub')::uuid;
  if not found then raise insufficient_privilege using message = 'Keine Freigabe'; end if;
  return details;
end $$;

create function public.ua_uebersicht() returns jsonb
language plpgsql stable security definer set search_path = '' as $$
declare details boolean := ua_privat.leserecht();
begin
  return (
    with daten as materialized (
      select gruppe, eingang, kennung from ua_privat.berichte
      where eingang >= now() - interval '720 hours'
    ), gruppen as (
      select b.gruppe, count(*) as anzahl, count(distinct b.kennung) as kennungen,
             max(b.eingang) as zuletzt, g.issue
      from daten b left join ua_privat.gruppen g using(gruppe)
      group by b.gruppe, g.issue
    ), tage as (
      select (eingang at time zone 'UTC')::date as tag, count(*) as anzahl from daten group by 1
    )
    select jsonb_build_object(
      'stand', now(), 'details', details,
      'kennungen', (select count(distinct kennung) from daten),
      'gruppen', coalesce((select jsonb_agg(g order by g.anzahl desc, g.zuletzt desc) from gruppen g),'[]'::jsonb),
      'tage', coalesce((select jsonb_object_agg(tag,anzahl) from tage),'{}'::jsonb)
    )
  );
end $$;

-- Der Freitext wird nur auf Anforderung und für einen einzigen Eintrag gelesen.
create function public.ua_einzelbericht(p_gruppe text, p_index integer, p_stand timestamptz)
returns jsonb language plpgsql stable security definer set search_path = '' as $$
begin
  if not ua_privat.leserecht() then raise insufficient_privilege using message = 'Keine Detailfreigabe'; end if;
  if p_index is null or p_index not between 0 and 7999 then raise invalid_parameter_value; end if;
  return (
    select jsonb_build_object('eingang',eingang,'bericht',bericht)
    from ua_privat.berichte
    where gruppe is not distinct from p_gruppe and eingang >= now() - interval '720 hours'
      and eingang <= p_stand
    order by eingang desc, beleg limit 1 offset p_index
  );
end $$;

revoke all on function ua_privat.leserecht(), public.ua_uebersicht(),
  public.ua_einzelbericht(text,integer,timestamptz) from public, anon, authenticated;
grant execute on function public.ua_uebersicht(), public.ua_einzelbericht(text,integer,timestamptz) to authenticated;
