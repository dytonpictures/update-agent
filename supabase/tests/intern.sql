begin;
insert into ua_privat.leserechte values
  ('00000000-0000-0000-0000-000000000001',false),
  ('00000000-0000-0000-0000-000000000002',true);
select public.ua_eingang(repeat('1',64),repeat('a',64),'agent:konfiguration','privater Inhalt');
select public.ua_eingang(repeat('2',64),repeat('a',64),null,'ungeklärt');
set local role authenticated;
do $$
declare daten jsonb;
begin
  assert not has_function_privilege('anon','public.ua_uebersicht()','EXECUTE');
  assert not has_function_privilege('anon','public.ua_einzelbericht(text,integer,timestamptz)','EXECUTE');
  begin
    perform public.ua_uebersicht();
    raise exception 'Fehlende Kennung akzeptiert';
  exception when insufficient_privilege then null;
  end;
  perform set_config('request.jwt.claims','{"sub":"00000000-0000-0000-0000-000000000003"}',true);
  begin
    perform public.ua_uebersicht();
    raise exception 'Fremdes Konto akzeptiert';
  exception when insufficient_privilege then null;
  end;
  perform set_config('request.jwt.claims','{"sub":"00000000-0000-0000-0000-000000000001"}',true);
  daten := public.ua_uebersicht();
  assert jsonb_array_length(daten->'gruppen') = 2 and daten->>'kennungen' = '1';
  assert not (daten->>'details')::boolean;
  assert daten::text not like '%privater Inhalt%' and daten::text not like '%' || repeat('a',64) || '%';
  begin
    perform public.ua_einzelbericht(null,0,now());
    raise exception 'Detailzugriff ohne Freigabe';
  exception when insufficient_privilege then null;
  end;
  perform set_config('request.jwt.claims','{"sub":"00000000-0000-0000-0000-000000000002"}',true);
  assert public.ua_einzelbericht('agent:konfiguration',0,now())->>'bericht' = 'privater Inhalt';
  assert public.ua_einzelbericht(null,0,now())->>'bericht' = 'ungeklärt';
  assert public.ua_einzelbericht(null,1,now()) is null;
end $$;
rollback;
